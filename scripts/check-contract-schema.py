#!/usr/bin/env python3
"""Development-only JSON Schema regression check; no benchmark/runtime dependency."""
import copy
import json
import random
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parent.parent
schema = json.loads((ROOT / "schemas/benchmark-preview-v2.schema.json").read_text())
Draft202012Validator.check_schema(schema)
validator = Draft202012Validator(schema)
fixture = json.loads(
    (ROOT / "tests/fixtures/results/preview-v2-incomplete.json").read_text()
)
validator.validate(fixture)

# Check the decimal-string grammar against integer arithmetic, including values
# beyond JavaScript's exact range and the precise u64 upper bound.
counter = Draft202012Validator(schema["$defs"]["counter"])
rng = random.Random(0)
values = [0, 1, 2**53 + 1, 2**64 - 1, 2**64, 10**20]
values += [rng.randrange(10**20) for _ in range(10000)]
for value in values:
    if counter.is_valid(str(value)) != (value <= 2**64 - 1):
        raise AssertionError(f"incorrect u64 bound: {value}")
for value in [0, -1, 1.0, None, "", "01", "+1", "-1", "1.0", "1e3", " 1", "1\n"]:
    if counter.is_valid(value):
        raise AssertionError(f"accepted noncanonical counter: {value!r}")
for field, value in [
    ("scores", {}),
    ("document_type", "repeat_series"),
    ("score_status", "available"),
    ("status", "unavailable"),
]:
    invalid = copy.deepcopy(fixture)
    invalid[field] = value
    if validator.is_valid(invalid):
        raise AssertionError(f"accepted invalid preview field: {field}")
series_schema=json.loads((ROOT / "schemas/repeat-series-v2.schema.json").read_text())
Draft202012Validator.check_schema(series_schema)
series_validator=Draft202012Validator(series_schema)
series_fixture=json.loads((ROOT / "tests/fixtures/results/repeat-v1-incomplete.json").read_text())
series_validator.validate(series_fixture)
for field,value in [("scores",{}),("score_status","available"),("protocol_id","future")]:
    invalid=copy.deepcopy(series_fixture);invalid[field]=value
    if series_validator.is_valid(invalid):
        raise AssertionError(f"accepted invalid repeat field: {field}")
engine_schema=json.loads((ROOT / "schemas/benchmark-engine-v2.schema.json").read_text())
Draft202012Validator.check_schema(engine_schema)
engine_validator=Draft202012Validator(engine_schema)
engine_fixture=json.loads((ROOT / "tests/fixtures/results/preview-engine-v2-incomplete.json").read_text())
engine_validator.validate(engine_fixture)
if validator.is_valid(engine_fixture) or engine_validator.is_valid(fixture):
    raise AssertionError("historical and executing preview schemas must stay separate")
for field,value in [("scores",{}),("protocol_id","cpu-v2-preview/core-v1")]:
    invalid=copy.deepcopy(engine_fixture);invalid[field]=value
    if engine_validator.is_valid(invalid):raise AssertionError(f"accepted invalid engine field: {field}")
invalid=copy.deepcopy(engine_fixture);del invalid['payload']['phases'][0]['execution']
if engine_validator.is_valid(invalid):raise AssertionError("accepted missing engine evidence")
print("Historical/engine preview and repeat schemas, fixtures, constraints and randomized u64 bounds passed.")
