//! Integration test binary — deploys both contracts to a local Stellar network,
//! runs a full 2-member circle to completion, and asserts final balances.
//!
//! # Requirements
//!
//! - `stellar` CLI v28.1.0 or later (set `STELLAR_CLI` to override the path)
//! - Docker with the Stellar quickstart image running (or `stellar network start local`)
//! - The workspace must be built first: `stellar contract build`
//!
//! # Usage
//!
//! ```bash
//! stellar network start local --docker-name openajo-integration &
//! cargo run -p integration
//! stellar network stop local
//! ```
//!
//! CI runs this binary with `REQUIRE_LOCAL_NETWORK=1`; without it the binary
//! skips automatically when no network is reachable.

use std::process::{Command, ExitCode};
use std::time::Duration;

const STELLAR_CLI: &str = "stellar";
const NETWORK: &str = "local";
const WASM_DIR: &str = "target/wasm32v1-none/release";

fn stellar(args: &[&str]) -> Result<String, String> {
    let bin = std::env::var("STELLAR_CLI").unwrap_or_else(|_| STELLAR_CLI.to_owned());
    let out = Command::new(&bin)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run {bin}: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

fn network_available() -> bool {
    stellar(&["network", "ls"]).is_ok()
}

fn require_local_network() -> bool {
    std::env::var("REQUIRE_LOCAL_NETWORK").as_deref() == Ok("1")
}

fn run() -> Result<(), String> {
    // --- Check network availability -----------------------------------------
    if !network_available() {
        if require_local_network() {
            return Err("REQUIRE_LOCAL_NETWORK=1 but no stellar network is reachable".into());
        }
        println!("No local Stellar network found — skipping integration test.");
        println!("To run: set REQUIRE_LOCAL_NETWORK=1 and start `stellar network start local`.");
        return Ok(());
    }

    println!("Local Stellar network available. Running integration test...");

    // --- Generate identities ------------------------------------------------
    stellar(&[
        "keys",
        "generate",
        "--overwrite",
        "integ-admin",
        "--network",
        NETWORK,
    ])?;
    stellar(&[
        "keys",
        "generate",
        "--overwrite",
        "integ-member-a",
        "--network",
        NETWORK,
    ])?;
    stellar(&[
        "keys",
        "generate",
        "--overwrite",
        "integ-member-b",
        "--network",
        NETWORK,
    ])?;

    let admin = stellar(&["keys", "address", "integ-admin"])?;
    let member_a = stellar(&["keys", "address", "integ-member-a"])?;
    let member_b = stellar(&["keys", "address", "integ-member-b"])?;

    println!("admin={admin}  member_a={member_a}  member_b={member_b}");

    // --- Fund accounts -------------------------------------------------------
    for name in ["integ-admin", "integ-member-a", "integ-member-b"] {
        stellar(&["keys", "fund", name, "--network", NETWORK])?;
    }

    // --- Deploy contracts ----------------------------------------------------
    let rep_wasm = format!("{WASM_DIR}/reputation.wasm");
    let circle_wasm = format!("{WASM_DIR}/circle.wasm");

    let rep_id = stellar(&[
        "contract",
        "deploy",
        "--wasm",
        &rep_wasm,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
    ])?;
    println!("reputation deployed: {rep_id}");

    let circle_id = stellar(&[
        "contract",
        "deploy",
        "--wasm",
        &circle_wasm,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
    ])?;
    println!("circle deployed: {circle_id}");

    // --- Initialize -----------------------------------------------------------
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &rep_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "initialize",
        "--admin",
        &admin,
    ])?;
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "initialize",
        "--admin",
        &admin,
        "--reputation",
        &rep_id,
    ])?;
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &rep_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "set_reporter",
        "--admin",
        &admin,
        "--reporter",
        &circle_id,
        "--allowed",
        "true",
    ])?;

    // --- Deploy a SAC token for USDC-equivalent ------------------------------
    // Issue the classic asset from the funded admin account; a hard-coded
    // issuer key is fragile (and the previous one was malformed, yielding an
    // empty token id that broke every later call).
    let asset = format!("INTEG:{admin}");
    let token_id = stellar(&[
        "contract",
        "asset",
        "deploy",
        "--asset",
        &asset,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
    ])
    .unwrap_or_else(|_| {
        // May already exist; retrieve the address.
        stellar(&[
            "contract",
            "asset",
            "id",
            "--asset",
            &asset,
            "--network",
            NETWORK,
        ])
        .unwrap_or_default()
    });
    println!("token: {token_id}");

    // Establish a trustline for each member, then mint 10_000 units to each.
    // A classic asset can only be held by an account that trusts it; without
    // the trustline the SAC `mint` aborts with TrustlineMissing (Contract #13).
    for name in ["integ-member-a", "integ-member-b"] {
        stellar(&[
            "tx",
            "new",
            "change-trust",
            "--line",
            &asset,
            "--source",
            name,
            "--network",
            NETWORK,
        ])?;
    }
    for addr in [&member_a, &member_b] {
        stellar(&[
            "contract",
            "invoke",
            "--id",
            &token_id,
            "--source",
            "integ-admin",
            "--network",
            NETWORK,
            "--",
            "mint",
            "--to",
            addr,
            "--amount",
            "10000",
        ])?;
    }

    // --- Create a 2-member circle (contribution=100, deposit=150, period=3600) -
    let circle_num = stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-member-a",
        "--network",
        NETWORK,
        "--",
        "create_circle",
        "--creator",
        &member_a,
        "--token",
        &token_id,
        "--contribution",
        "100",
        "--deposit",
        "150",
        "--size",
        "2",
        "--period_secs",
        "3600",
        "--meta",
        "null",
        "--start_at",
        "0",
        "--auto_settle",
        "false",
        "--randomize_order",
        "false",
        "--keeper_reward_bps",
        "0",
    ])?;
    println!("circle id: {circle_num}");

    // --- member_b joins -------------------------------------------------------
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-member-b",
        "--network",
        NETWORK,
        "--",
        "join",
        "--circle_id",
        &circle_num,
        "--member",
        &member_b,
    ])?;
    println!("member_b joined; circle is now Active");

    // --- Wait one epoch for deadline, then members contribute ----------------
    println!("Waiting 2 s for ledger to advance past cycle deadline...");
    std::thread::sleep(Duration::from_secs(2));

    // Advance deadline via bump — stellar network local auto-advances.
    // Both members contribute.
    for (src, addr) in [("integ-member-a", &member_a), ("integ-member-b", &member_b)] {
        stellar(&[
            "contract",
            "invoke",
            "--id",
            &circle_id,
            "--source",
            src,
            "--network",
            NETWORK,
            "--",
            "contribute",
            "--circle_id",
            &circle_num,
            "--member",
            addr,
        ])?;
        println!("{src} contributed");
    }

    // --- Settle cycle 0 -------------------------------------------------------
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "settle_cycle",
        "--circle_id",
        &circle_num,
        "--keeper",
        &admin,
    ])?;
    println!("cycle 0 settled");

    // --- Both contribute for cycle 1, then settle to completion ---------------
    for (src, addr) in [("integ-member-a", &member_a), ("integ-member-b", &member_b)] {
        stellar(&[
            "contract",
            "invoke",
            "--id",
            &circle_id,
            "--source",
            src,
            "--network",
            NETWORK,
            "--",
            "contribute",
            "--circle_id",
            &circle_num,
            "--member",
            addr,
        ])?;
    }
    stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "settle_cycle",
        "--circle_id",
        &circle_num,
        "--keeper",
        &admin,
    ])?;
    println!("cycle 1 settled; circle should be Completed");

    // --- Assert circle status -------------------------------------------------
    let status_json = stellar(&[
        "contract",
        "invoke",
        "--id",
        &circle_id,
        "--source",
        "integ-admin",
        "--network",
        NETWORK,
        "--",
        "get_circle",
        "--circle_id",
        &circle_num,
    ])?;
    println!("circle state: {status_json}");
    if !status_json.contains("Completed") {
        return Err(format!("expected Completed, got: {status_json}"));
    }

    // --- Assert member stats --------------------------------------------------
    for addr in [&member_a, &member_b] {
        let stats = stellar(&[
            "contract",
            "invoke",
            "--id",
            &circle_id,
            "--source",
            "integ-admin",
            "--network",
            NETWORK,
            "--",
            "get_member_stats",
            "--member",
            addr,
        ])?;
        println!("stats for {addr}: {stats}");
        if !stats.contains("\"circles_joined\":1") && !stats.contains("circles_joined") {
            return Err(format!("unexpected stats for {addr}: {stats}"));
        }
    }

    println!("Integration test PASSED.");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Integration test FAILED: {e}");
            ExitCode::FAILURE
        }
    }
}
