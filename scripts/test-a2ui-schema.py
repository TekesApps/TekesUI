"""Regression cases for the offline A2UI v1 schema verifier."""
import json
from pathlib import Path
import runpy
import unittest

module = runpy.run_path(str(Path(__file__).with_name("check-a2ui-schema.py")))
rules = module["validators"]()
target = module["FIXTURES"] / "official-target.jsonl"


def fixture(flow, key):
    for line in target.read_text(encoding="utf-8").splitlines():
        record = json.loads(line)
        if record["flow"] == flow and key in record["payload"]:
            return record["payload"], rules[record["schema"]]
    raise AssertionError(f"missing {flow} {key}")


class SchemaTests(unittest.TestCase):
    def test_component_and_extension_identifiers(self):
        message, rule = fixture("A", "createSurface")
        surface = message["createSurface"]
        node = surface["components"][0]
        for name, valid in [("甲_1", True), ("_ok", True), ("1甲", False), ("x-y", False)]:
            with self.subTest(name=name):
                node["id"] = name
                self.assertEqual(rule.is_valid(message), valid)
                node["id"] = "root"
                surface["metadata"] = {"extensions": {name: True}}
                self.assertEqual(rule.is_valid(message), valid)
                del surface["metadata"]

    def test_invalid_calendar_date_fails_without_optional_format_packages(self):
        message, rule = fixture("A", "action")
        self.assertTrue(rule.is_valid(message))
        message["action"]["timestamp"] = "2026-02-30T10:00:00Z"
        self.assertFalse(rule.is_valid(message))

    def test_error_path_and_exclusive_ids(self):
        errors = [json.loads(line) for line in target.read_text(encoding="utf-8").splitlines()]
        cases = {r["payload"]["error"]["code"]: r["payload"] for r in errors if "error" in r["payload"]}
        rule = rules["renderer_to_agent.json"]
        for message in cases.values():
            self.assertTrue(rule.is_valid(message))
        del cases["VALIDATION_FAILED"]["error"]["path"]
        cases["INTEGRITY_ERROR"]["error"]["functionCallId"] = "extra"
        for message in cases.values():
            self.assertFalse(rule.is_valid(message))

    def test_capabilities_require_catalog_schema_and_models_require_objects(self):
        capabilities, rule = fixture("A", "1.0")
        self.assertTrue(rule.is_valid(capabilities))
        capabilities["1.0"]["inlineCatalogs"] = [{}]
        self.assertFalse(rule.is_valid(capabilities))
        model, rule = fixture("A", "surfaces")
        self.assertTrue(rule.is_valid(model))
        model["surfaces"]["invalid"] = 7
        self.assertFalse(rule.is_valid(model))


if __name__ == "__main__":
    unittest.main()
