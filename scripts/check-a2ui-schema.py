#!/usr/bin/env python3
"""Validate the A2UI consumer's target fixtures and optional live export, offline."""
import argparse
from collections import Counter
from datetime import datetime
import json
from pathlib import Path
import re
import sys

from jsonschema import Draft202012Validator, FormatChecker
from referencing import Registry, Resource

FIXTURES = Path(__file__).resolve().parents[1] / "examples/a2ui-consumer/fixtures"
BASE = "https://a2ui.org/specification/v1_0/"
SCHEMAS = (
    "common_types.json", "catalog_definition.json",
    "agent_to_renderer.json", "renderer_to_agent.json",
    "agent_capabilities.json", "renderer_capabilities.json", "renderer_data_model.json",
)
FORMATS = FormatChecker()


@FORMATS.checks("a2ui-identifier")
def identifier(value):
    # Python identifiers use the Unicode XID classes plus underscore.
    return not isinstance(value, str) or value.isidentifier()


@FORMATS.checks("date-time", raises=ValueError)
def timestamp(value):
    # Explicitly check our RFC 3339 timestamps even without jsonschema's format extras.
    if not isinstance(value, str):
        return True
    if not re.fullmatch(
        r"[0-9]{4}-[0-9]{2}-[0-9]{2}[Tt][0-9]{2}:[0-9]{2}:[0-9]{2}"
        r"(?:\.[0-9]+)?(?:[Zz]|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])", value
    ):
        return False
    return datetime.fromisoformat(value.upper().replace("Z", "+00:00")).tzinfo is not None


def validators():
    schemas = {}
    for name in SCHEMAS:
        schema = json.loads((FIXTURES / "official-v1" / name).read_text(encoding="utf-8"))
        if schema["$id"] != BASE + name:
            raise ValueError(f"unexpected schema ID in {name}")
        schemas[name] = schema

    # Python re does not support ECMAScript Unicode property escapes. Translate
    # only these two exact XID constraints in memory, leaving jsonschema intact.
    defs = schemas["common_types.json"]["$defs"]
    component, extensions = defs["ComponentId"], defs["Extensions"]
    xid = r"^[\p{XID_Start}_][\p{XID_Continue}]*$"
    if (component.pop("pattern") != xid or extensions.pop("patternProperties") != {xid: {}}
            or extensions.pop("additionalProperties") is not False):
        raise ValueError("review updated ComponentId and Extensions constraints")
    component["format"] = "a2ui-identifier"
    extensions["propertyNames"] = {"format": "a2ui-identifier"}

    # Registry() refuses missing resources. No network or filesystem resolver.
    registry = Registry().with_resources(
        (s["$id"], Resource.from_contents(s)) for s in schemas.values()
    )
    return {name: Draft202012Validator(schema, registry=registry, format_checker=FORMATS)
            for name, schema in schemas.items()}


def check(records, rules, label):
    counts = Counter()
    for index, record in enumerate(records, start=1):
        name = record["schema"]
        error = next(rules[name].iter_errors(record["payload"]), None)
        if error:
            raise ValueError(f"{label} record {index}, {name}, {error.json_path}: {error.validator}")
        counts[name] += 1
    return counts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exports", type=argparse.FileType("r", encoding="utf-8"),
                        help="JSON array from --export-schema-cases, or - for stdin")
    args = parser.parse_args()
    rules = validators()
    target = FIXTURES / "official-target.jsonl"
    frames = [json.loads(line) for line in target.read_text(encoding="utf-8").splitlines()]
    if Counter(f["flow"] for f in frames) != {"A": 7, "B": 6, "C": 3}:
        raise ValueError("incomplete official-target flows")
    summary = {"target": check(frames, rules, "official-target")}
    if args.exports:
        cases = json.load(args.exports)
        counts = check(cases, rules, "consumer")
        expected = {"catalog_definition.json": 7, "agent_to_renderer.json": 12,
                    "renderer_to_agent.json": 4, "renderer_data_model.json": 8}
        if counts != expected:
            raise ValueError(f"unexpected export coverage: {dict(counts)}")
        summary["consumer"] = counts
    print(json.dumps(summary, sort_keys=True))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError) as error:
        sys.exit(f"A2UI verification failed: {error}")
