import json
import os
import tempfile
import unittest

import advisories
import preview
import wasm_size

ID = "C" + "A" * 55


def write(data):
    handle = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
    with handle:
        json.dump(data, handle)
    return handle.name


class WasmSize(unittest.TestCase):
    def test_warns_only_above_five_percent(self):
        report = wasm_size.report({"circle": 1000, "reputation": 1000}, {"circle": 1051, "reputation": 1050})
        self.assertIn("| circle | 1000 | 1051 | +51 (+5.10%) ⚠️ |", report)
        self.assertIn("| reputation | 1000 | 1050 | +50 (+5.00%) |", report)
        self.assertIn("**circle** grew", report)

    def test_drops_anything_that_is_not_a_size(self):
        path = write({"circle": "<img src=x>", "reputation": 10, "other": 1})
        self.addCleanup(os.remove, path)
        self.assertEqual(wasm_size.load(path), {"reputation": 10})


class Preview(unittest.TestCase):
    def test_renders_both_ids(self):
        path = write({"circle_contract_id": ID, "reputation_contract_id": ID})
        self.addCleanup(os.remove, path)
        self.assertEqual(preview.render(path, "abcdef123").count(ID), 4)

    def test_rejects_a_forged_id(self):
        path = write({"circle_contract_id": ID + "](http://x)", "reputation_contract_id": ID})
        self.addCleanup(os.remove, path)
        with self.assertRaises(ValueError):
            preview.render(path, "abcdef123")


class Advisories(unittest.TestCase):
    report = {
        "vulnerabilities": {
            "list": [
                {"advisory": {"id": "RUSTSEC-2026-0001", "title": "bad"}, "package": {"name": "a", "version": v}}
                for v in ("1.0.0", "2.0.0")
            ]
        }
    }

    def test_one_issue_per_advisory(self):
        issues = advisories.new_issues(self.report, [])
        self.assertEqual(len(issues), 1)
        self.assertEqual(issues[0]["labels"], ["security-advisory"])
        self.assertIn("`a 2.0.0`", issues[0]["body"])

    def test_skips_an_advisory_with_an_open_issue(self):
        self.assertEqual(advisories.new_issues(self.report, ["[RUSTSEC-2026-0001] bad"]), [])


if __name__ == "__main__":
    unittest.main()
