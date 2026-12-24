"""Offline regression tests for the parallel smoke test runner."""

import unittest

from scripts.run_smoke_tests_parallel import parse_json_result


class PythonResultTests(unittest.TestCase):
    def test_connector_failure_before_any_scenarios(self):
        error = "import error: missing example dependency"
        data = [
            {
                "connector": "example",
                "status": "failed",
                "scenarios": {},
                "error": error,
            }
        ]

        result = parse_json_result("python", "example", data)

        self.assertEqual(result.status, "failed")
        self.assertEqual(result.error, error)
        self.assertEqual(result.flows, [])

    def test_scenario_failure_preserves_flow_details(self):
        scenarios = {
            "first": {"status": "passed"},
            "second": {"status": "failed", "error": "unexpected result"},
        }
        for record in (
            {"status": "failed", "scenarios": scenarios},
            {"scenarios": scenarios},
        ):
            with self.subTest(record=record):
                result = parse_json_result("python", "example", [record])
                self.assertEqual(result.status, "failed")
                self.assertEqual(result.flows[1].detail, "unexpected result")

    def test_skipped_connector(self):
        data = [
            {
                "status": "skipped",
                "scenarios": {"skipped": True, "reason": "no_examples_dir"},
            }
        ]
        self.assertEqual(parse_json_result("python", "example", data).status, "skipped")
