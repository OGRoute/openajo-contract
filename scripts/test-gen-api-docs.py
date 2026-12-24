#!/usr/bin/env python3
"""Tests for gen-api-docs.py. Run: python3 scripts/test-gen-api-docs.py"""

import importlib.util
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("gen_api_docs", HERE / "gen-api-docs.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

SAMPLE = '''
use soroban_sdk::*;

#[contract]
pub struct C;

#[contractimpl]
impl C {
    /// Admin only: do the thing.
    ///
    /// Second paragraph with [`Other`] and [`Self::x`](Self::x).
    #[allow(deprecated)]
    pub fn do_thing(env: Env, admin: Address, n: u32) {
        admin.require_auth();
        let _ = { n };
    }

    /// Reads a value.
    pub fn get_value(
        env: Env,
        id: u32,
        who: Option<Address>,
    ) -> Option<Thing> {
        None
    }

    fn private(env: Env) {}
}

/// A thing.
#[contracttype]
#[derive(Clone)]
pub struct Thing {
    /// The count.
    pub count: u32,
    pub owner: Address,
}

#[contracterror]
#[repr(u32)]
pub enum Error {
    /// Raised when | pipes.
    Bad = 1,
}
'''


class Parse(unittest.TestCase):
    def test_public_functions_only_and_env_dropped(self):
        fns = mod.functions(SAMPLE)
        self.assertEqual([f["name"] for f in fns], ["do_thing", "get_value"])
        self.assertEqual(fns[0]["args"], [("admin", "Address"), ("n", "u32")])
        self.assertIsNone(fns[0]["ret"])

    def test_multiline_signature_and_return_type(self):
        fn = mod.functions(SAMPLE)[1]
        self.assertEqual(fn["args"], [("id", "u32"), ("who", "Option<Address>")])
        self.assertEqual(fn["ret"], "Option<Thing>")

    def test_doc_comment_kept_and_rustdoc_links_flattened(self):
        doc = "\n".join(mod.functions(SAMPLE)[0]["doc"])
        self.assertIn("Admin only: do the thing.", doc)
        self.assertIn("`Other`", doc)
        self.assertNotIn("](", doc)

    def test_types_and_errors(self):
        types = mod.type_defs(SAMPLE)
        self.assertEqual(types["Thing"]["kind"], "struct")
        self.assertEqual([e[0] for e in types["Thing"]["entries"]], ["pub count: u32", "pub owner: Address"])
        self.assertEqual(types["Error"]["attr"], "contracterror")
        self.assertEqual(types["Error"]["entries"][0][0], "Bad = 1")


class Examples(unittest.TestCase):
    def test_read_only_detection(self):
        for name in ("get_value", "is_paused", "version", "total_circles"):
            self.assertTrue(mod.is_read_only(name), name)
        for name in ("join", "settle_cycle", "set_fee"):
            self.assertFalse(mod.is_read_only(name), name)

    def test_example_uses_the_actor_and_omits_options(self):
        types = mod.type_defs(SAMPLE)
        fn = mod.functions(SAMPLE)[1]
        text, note = mod.example("circle", fn, types)
        self.assertIn("--send=no", text)
        self.assertIn("-- get_value", text)
        self.assertIn("--id 1", text)
        self.assertNotIn("--who", text)
        self.assertIn("`who`", note)
        text, _ = mod.example("circle", mod.functions(SAMPLE)[0], types)
        self.assertIn("--source admin", text)
        self.assertNotIn("--send=no", text)
        self.assertIn('--admin "$ADMIN"', text)

    def test_struct_sample_is_json_with_nested_placeholders(self):
        types = mod.type_defs(SAMPLE)
        self.assertEqual(mod.sample("Thing", "t", types), "'{\"count\": 1, \"owner\": \"<OWNER>\"}'")


class Generated(unittest.TestCase):
    def test_every_public_function_of_the_real_contracts_is_documented(self):
        text = mod.render()
        for contract in mod.CONTRACTS:
            source = (mod.ROOT / "contracts" / contract / "src" / "lib.rs").read_text(encoding="utf-8")
            for fn in mod.functions(source):
                self.assertIn(f"### `{contract}::{fn['name']}`", text)
        self.assertIn("stellar contract invoke", text)

    def test_committed_page_is_current(self):
        committed = mod.OUT.read_text(encoding="utf-8").replace("\r\n", "\n")
        self.assertEqual(committed, mod.render())


if __name__ == "__main__":
    unittest.main()
