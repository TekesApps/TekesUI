#!/usr/bin/env python3
"""Reject misleading native-scroll acceptance reports."""
import copy
import contextlib
import io
import json
import subprocess
import sys
import tempfile
from types import SimpleNamespace
from unittest import mock
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('scroll_summary', Path(__file__).with_name('f1-scroll-summary.py'))
summary = importlib.util.module_from_spec(spec)
spec.loader.exec_module(summary)


spec = importlib.util.spec_from_file_location('scroll_measure', Path(__file__).with_name('measure-scroll-pages-quiet.py'))
measure = importlib.util.module_from_spec(spec)
spec.loader.exec_module(measure)


spec = importlib.util.spec_from_file_location('scroll_repair_summary', Path(__file__).with_name('summarize-scroll-repair.py'))
repair_summary = importlib.util.module_from_spec(spec)
spec.loader.exec_module(repair_summary)


def fixture():
    return {
        'completed': True, 'config': {'seconds': 2/120},
        'stats': {'frames': 3, 'rendered_frames': 3, 'refresh_interval_ms': 1000/120,
                  'cpu_ms': {'max': 1}, 'drops': {'dropped_refreshes': 0}},
        'visibility': {'occluded_callbacks': 0, 'non_key_callbacks': 0},
        'presentation': {'missing_receipts': 0, 'not_presented': 0, 'duplicate_drawable_serials': 0,
                         'samples': [[0, 1+i/120, 0] for i in range(3)]},
        'idle_after': {'display_link_callbacks': 0, 'wait_s': 5.0}}


class ScrollAcceptance(unittest.TestCase):
    def test_complete_visible_timeline(self):
        self.assertEqual(summary.strict_verdict(fixture()), [])

    def test_single_actual_drop_rejects_good_cpu_and_callback_metrics(self):
        report = fixture()
        report['presentation']['samples'][-1][1] += 1/120
        self.assertIn('actual_presentation_gap_or_invalid_timeline', summary.strict_verdict(report))

    def test_requested_refresh_does_not_certify_actual_100hz(self):
        report = fixture()
        report['presentation']['samples'] = [[0, 1+i/100, 0] for i in range(3)]
        self.assertIn('actual_refresh_not_120hz', summary.strict_verdict(report))

    def test_receipts_visibility_duration_and_old_metadata_are_required(self):
        mutations = [lambda r: r['presentation'].update(missing_receipts=1),
                     lambda r: r['presentation'].update(not_presented=1),
                     lambda r: r['presentation'].update(duplicate_drawable_serials=1),
                     lambda r: r['presentation']['samples'].pop(),
                     lambda r: r['visibility'].update(non_key_callbacks=1),
                     lambda r: r['visibility'].update(occluded_callbacks=1),
                     lambda r: r.pop('visibility'),
                     lambda r: r['config'].update(seconds=60),
                     lambda r: r['stats'].update(rendered_frames=2),
                     lambda r: r['stats']['drops'].update(dropped_refreshes=1),
                     lambda r: r['idle_after'].update(display_link_callbacks=1)]
        for mutation in mutations:
            report = copy.deepcopy(fixture())
            mutation(report)
            self.assertTrue(summary.strict_verdict(report))

    def test_late_receipts_do_not_erase_a_failed_drain(self):
        for drain in ({'finished': True, 'timed_out': True, 'unpresented': 0},
                      {'finished': False, 'timed_out': False, 'unpresented': 0},
                      {'finished': True, 'timed_out': False, 'unpresented': 1}):
            report = fixture()
            report['presentation_drain'] = drain
            self.assertIn('presentation_drain_failed_or_unfinished', summary.strict_verdict(report))

    def test_timer_only_liveness_proof_cannot_certify_performance(self):
        report = fixture()
        report['presentation_drain'] = {'finished': True, 'timed_out': False,
                                        'unpresented': 0, 'timer_only_diagnostic': True}
        self.assertIn('drain_timer_only_diagnostic', summary.strict_verdict(report))

    def test_early_close_rejects_otherwise_complete_report(self):
        for wait in (4.999, None, float('nan')):
            report = fixture()
            report['idle_after']['wait_s'] = wait
            self.assertIn('idle_observation_short_or_unknown', summary.strict_verdict(report))

    def test_nonfinite_and_hidden_callback_costs_reject(self):
        for value in (9, float('nan'), float('inf')):
            report = fixture()
            report['samples'] = {'columns': ['cpu_ms'], 'rows': [[1], [value]]}
            self.assertTrue(summary.strict_verdict(report))
        report = fixture()
        report['presentation']['samples'][1][1] = float('nan')
        self.assertTrue(summary.strict_verdict(report))


class QuietMethodAcceptance(unittest.TestCase):
    @staticmethod
    def sample(ws_cpu=45, external_cpu=20):
        # Real usage() classification with equivalent cumulative CPU deltas;
        # no ps snapshot, native process, or elapsed measurement is executed.
        return measure.quiet.usage((0, {}), (3, {
            402: (ws_cpu*3/100, '/System/WindowServer'),
            999: (external_cpu*3/100, '/other/task'),
        }), '/fake/app', set(), 30, 100)

    def run_case(self, before, during, options=()):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binary = root/'not-executable'
            binary.write_bytes(b'offline fake child, never executed')
            out = root/'reports'
            report = fixture()
            report['process'] = {'cpu_percent_while_scrolling': 1.0}
            clock = [0.0]
            rows = iter([copy.deepcopy(before)]+[copy.deepcopy(r) for r in during])
            def sleep(seconds): clock[0] += seconds
            def launch(_argv, *, env, **_kwargs):
                Path(env['TEKES_PERF_OUT']).write_text(json.dumps(report))
                polls = iter([None]*len(during)+[0])
                return SimpleNamespace(pid=1000, returncode=0, poll=lambda: next(polls))
            argv = ['measure', '--binary', str(binary), '--out', str(out),
                    '--prefix', 'case', '--content', 'scroll-area',
                    '--seconds', str(2/120), '--stable-seconds', '3',
                    '--wait-seconds', '3', '--interval', '3', *options]
            with mock.patch.object(sys, 'argv', argv), \
                 mock.patch.object(measure.time, 'sleep', sleep), \
                 mock.patch.object(measure.time, 'monotonic', lambda: clock[0]), \
                 mock.patch.object(measure.quiet, 'snapshot', return_value=None), \
                 mock.patch.object(measure.quiet, 'usage', side_effect=lambda *a: next(rows)), \
                 mock.patch.object(measure.subprocess, 'Popen', side_effect=launch) as child, \
                 contextlib.redirect_stdout(io.StringIO()):
                code = 0
                try: measure.main()
                except SystemExit as error: code = error.code
            audit = json.loads((out/'case-scroll-area-ambient.json').read_text())
            summary_path, receipt_path = out/'case-summary.json', out/'case-scroll-area-run.json'
            result = json.loads(summary_path.read_text())[0] if summary_path.exists() else None
            receipt = json.loads(receipt_path.read_text()) if receipt_path.exists() else None
            return code, child.call_count, audit, result, receipt

    def test_ws_only_new_method_records_both_results_without_rewriting_raw(self):
        row = self.sample()
        self.assertFalse(row['quiet'])
        self.assertTrue(row['cpu_attribution']['known_external']['below_limits'])
        code, calls, audit, result, receipt = self.run_case(row, [row], ['--quiet-method', 'known-external'])
        self.assertEqual((code, calls), (0, 1))
        self.assertFalse(audit['raw_gate_passed'])
        self.assertTrue(audit['selected_gate_passed'])
        self.assertFalse(result['raw_ambient_cpu_below_limits'])
        self.assertTrue(result['selected_ambient_cpu_below_limits'])
        self.assertTrue(result['quiet_gate_and_zero_drop_pass'])
        self.assertEqual(receipt['quiet_method_id'], measure.QUIET_METHODS['known-external'])
        self.assertFalse(receipt['raw_gate_passed'])
        self.assertTrue(receipt['selected_ambient_cpu_below_limits'])
        for key, value in row.items(): self.assertEqual(audit['during'][0][key], value)

    def test_independent_external_excess_rejects_admission_and_during(self):
        bad, good = self.sample(external_cpu=40), self.sample()
        code, calls, audit, result, _ = self.run_case(bad, [], ['--quiet-method', 'known-external'])
        self.assertEqual((code, calls), (3, 0))
        self.assertFalse(audit['gate_passed'])
        self.assertIsNone(result)
        _, _, _, result, _ = self.run_case(good, [bad], ['--quiet-method', 'known-external'])
        self.assertFalse(result['selected_ambient_cpu_below_limits'])
        self.assertFalse(result['quiet_gate_and_zero_drop_pass'])

    def test_empty_during_never_passes(self):
        _, _, audit, result, receipt = self.run_case(self.sample(), [], ['--quiet-method', 'known-external'])
        self.assertEqual(audit['during'], [])
        self.assertFalse(result['ambient_cpu_below_limits'])
        self.assertFalse(result['quiet_gate_and_zero_drop_pass'])
        self.assertFalse(receipt['selected_ambient_cpu_below_limits'])

    def test_shared_desktop_diagnostic_never_passes_either_gate(self):
        row = self.sample(ws_cpu=0)
        _, _, audit, result, _ = self.run_case(row, [row], ['--quiet-method', 'known-external', '--shared-desktop-diagnostic'])
        self.assertFalse(audit['raw_gate_passed'])
        self.assertFalse(audit['selected_gate_passed'])
        self.assertFalse(result['quiet_gate_and_zero_drop_pass'])
        self.assertFalse(result['raw_quiet_gate_and_zero_drop_pass'])

    def test_old_default_is_raw_and_keeps_old_outcomes(self):
        code, calls, audit, result, _ = self.run_case(self.sample(), [])
        self.assertEqual((code, calls), (3, 0))
        self.assertEqual(audit['quiet_method'], 'raw')
        self.assertFalse(audit['gate_passed'])
        self.assertIsNone(result)
        row = self.sample(ws_cpu=0)
        _, _, audit, result, receipt = self.run_case(row, [row])
        self.assertTrue(result['quiet_gate_and_zero_drop_pass'])
        self.assertEqual(result['raw_ambient_cpu_below_limits'], result['ambient_cpu_below_limits'])
        self.assertEqual(receipt['quiet_method'], 'raw')
        self.assertTrue(audit['external_process_cpu_below_threshold_during_all_samples'])


    def test_known_external_reuses_total_and_heavy_process_blockers(self):
        for processes in ({pid: (.28*3, '/other/task') for pid in range(10,14)},
                          {10: (.02*3, '/tools/cargo')}):
            row = measure.quiet.usage((0, {}), (3, processes), '/fake/app', set(), 30, 100)
            self.assertFalse(measure.quiet_sample_passed(row, 'known-external'))


class ScrollRepairSummaryAcceptance(unittest.TestCase):
    @staticmethod
    def repair_fixture():
        report = fixture()
        report.update({
            'tekesui': {'commit': '2dee8be9a2c75eba2e32fc9f1a7aa2b5453c0be4'},
            'machine': {'model': 'Mac16,1', 'chip': 'Apple M4', 'os': 'macOS 26.6.2', 'os_build': '25G83'},
            'display': {'builtin': True, 'max_fps': 120, 'scale': 2.0, 'screen': 'Built-in Retina Display'},
            'gpu_timing': {'enabled': True},
            'process': {'cpu_percent_while_scrolling': 12.5, 'cpu_rate_peak_250ms_percent': 15.0},
            'visibility': {
                'occluded_callbacks': 0,
                'non_key_callbacks': 0,
                'changes_target_s_occluded_key': [[1.0, False, True]],
            },
        })
        report['config'].update(content='scroll-area', speed_pt_s=1200.0)
        report['stats'].update({
            'cpu_ms': {'p50': 2.0, 'p95': 2.8, 'p99': 2.9, 'max': 3.0},
            'cpu_active_ms': {'p50': 1.9, 'p95': 2.7, 'p99': 2.8, 'max': 2.9},
            'acquire_ms': {'p50': 0.05, 'p95': 0.08, 'p99': 0.09, 'max': 0.1},
            'build_ms': {'p50': 1.2, 'p95': 1.6, 'p99': 1.8, 'max': 1.9},
            'gpu_ms': {'p50': 1.1, 'p95': 1.5, 'p99': 1.7, 'max': 2.0},
            'target_interval_ms': {'p50': 8.333, 'p95': 8.333, 'p99': 8.333, 'max': 8.333},
            'drops': {'late_frames': 0, 'dropped_refreshes': 0, 'longest_drop_run': 0},
        })
        report['presentation'].update({
            'receipts': 3,
            'gaps_over_1_5_refresh': 0,
            'interval_ms': {'p50': 8.333, 'p95': 8.333, 'p99': 8.333, 'max': 8.333},
            'target_lateness_ms': {'p50': 1.0, 'p95': 1.2, 'p99': 1.3, 'max': 1.4},
        })
        report['idle_after'].update(cpu_ms=1.0)
        return report

    def test_paired_focus_reports_reject_last_frame_non_key_across_both_entrypoints(self):
        foreground = self.repair_fixture()
        defocused = copy.deepcopy(foreground)
        defocused['visibility']['non_key_callbacks'] = 1
        defocused['visibility']['changes_target_s_occluded_key'] = [
            [1.0, False, True],
            [1.0 + 2 / 120, False, False],
        ]
        self.assertEqual(summary.strict_verdict(foreground), [])
        self.assertEqual(summary.strict_verdict(defocused), ['visibility_invalid_or_unrecorded'])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fg_path = root / 'foreground.json'
            bg_path = root / 'last-frame-non-key.json'
            fg_path.write_text(json.dumps(foreground))
            bg_path.write_text(json.dumps(defocused))
            self.assertEqual(summary.main([str(fg_path)]), 0)
            self.assertEqual(summary.main([str(bg_path)]), 1)
            raw = subprocess.check_output(
                [sys.executable, str(Path(__file__).with_name('summarize-scroll-repair.py')),
                 str(fg_path), str(bg_path)],
                text=True,
            )
            runs = json.loads(raw)['runs']
            self.assertTrue(runs[0]['passed_presentation_gate'])
            self.assertTrue(runs[0]['passed_strict_gate'])
            self.assertEqual(runs[0]['failures'], [])
            self.assertFalse(runs[1]['passed_presentation_gate'])
            self.assertFalse(runs[1]['passed_strict_gate'])
            self.assertEqual(runs[1]['failures'], ['visibility_invalid_or_unrecorded'])

    def test_repair_summary_rejects_occluded_and_missing_visibility(self):
        mutations = [
            lambda r: r['visibility'].update(occluded_callbacks=1),
            lambda r: r['visibility'].update(non_key_callbacks=1),
            lambda r: r.pop('visibility'),
            lambda r: r.update(visibility=None),
            lambda r: r['visibility'].pop('non_key_callbacks'),
            lambda r: r['visibility'].update(non_key_callbacks=False),
            lambda r: r['visibility'].update(occluded_callbacks=False),
        ]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'report.json'
            for mutate in mutations:
                report = self.repair_fixture()
                mutate(report)
                path.write_text(json.dumps(report))
                row = repair_summary.summarize_report(path)
                self.assertFalse(row['passed_presentation_gate'])
                self.assertFalse(row['passed_strict_gate'])
                self.assertIn('visibility_invalid_or_unrecorded', row['failures'])

    def test_repair_summary_preserves_cpu_gpu_presentation_and_idle_checks(self):
        checks = [
            (lambda r: r['stats']['cpu_ms'].update(max=9.0), 'cpu_ms peak exceeds refresh budget'),
            (lambda r: r['stats'].update(gpu_ms=None), 'GPU counters disabled; GPU time unverified in this run'),
            (lambda r: r['stats']['gpu_ms'].update(max=9.0), 'gpu_ms peak exceeds refresh budget'),
            (lambda r: r['presentation'].update(gaps_over_1_5_refresh=1), 'actual presentation skipped refreshes'),
            (lambda r: r['presentation'].update(not_presented=1), 'drawable was not presented'),
            (lambda r: r['presentation'].update(receipts=2), 'missing presentation receipts'),
            (lambda r: r['stats']['drops'].update(dropped_refreshes=1), 'display callback skipped refreshes'),
            (lambda r: r['idle_after'].update(display_link_callbacks=1), 'idle display callbacks did not stop'),
            (lambda r: r.update(idle_after=None), 'idle display callbacks did not stop'),
        ]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / 'report.json'
            for mutate, expected in checks:
                report = self.repair_fixture()
                mutate(report)
                path.write_text(json.dumps(report))
                row = repair_summary.summarize_report(path)
                self.assertFalse(row['passed_strict_gate'])
                self.assertIn(expected, row['failures'])


if __name__ == '__main__':
    unittest.main()
