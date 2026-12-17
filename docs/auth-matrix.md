# Auth Matrix — Circle Contract

This document lists every entry point that calls `require_auth()` and identifies
which address must sign the transaction.

| Entry Point | Auth required from | Notes |
|---|---|---|
| `initialize` | `admin` | One-time setup; admin takes control of the contract |
| `create_circle` | `creator` | Creator pays the deposit; deposit transfer is a sub-auth |
| `create_circle_with_grace` | `creator` | Same as `create_circle` |
| `create_circle_with_params` | `creator` | Same as `create_circle` |
| `join` | `member` | Member pays the deposit; deposit transfer is a sub-auth |
| `contribute` | `member` | Member transfers `contribution` tokens to the escrow |
| `cancel` | `creator` | Only the circle's creator can cancel an open circle |
| `set_payout_order` | `admin` (global) | Requires the global contract admin |
| `swap_positions` | `admin` (global) | Requires the global contract admin |
| `transfer_membership` | `admin` (global) | Requires the global contract admin |
| `delete_contribution` | `admin` (global) | Requires the global contract admin |
| `mark_stalled` | `admin` (global) | Requires the global contract admin |
| `resume_circle` | `admin` (global) | Requires the global contract admin |
| `create_circle_in_group` | `creator` | Same as `create_circle` |
| `join_with_referrer` | `member` | Same auth as `join`; referrer address is informational only |
| `set_referral_bps` | `admin` (global) | Requires the global contract admin |
| `set_fee` | `admin` (global) | Requires the global contract admin |
| `set_reputation` | `admin` (global) | Requires the global contract admin |

## Entry points with no `require_auth`

These read-only or permissionless operations are callable by anyone:

- `settle_cycle` — permissionless keeper; `keeper` address receives reward but needs no auth
- `get_circle`, `get_member`, `get_unpaid`, `next_recipient`, `is_due`, `pot_preview`
- `has_paid`, `cycle_deadline`, `version`
- `create_circle_with_params` (params form) — creator auth still required inside

## Test coverage

Auth placement is exercised by the following tests in `contracts/circle/src/test.rs`:

- `initialize_requires_admin_auth`
- `create_circle_requires_creator_auth`
- `create_circle_zero_deposit_requires_creator_auth`
- `join_requires_member_auth`
- `contribute_requires_member_auth`
- `cancel_requires_creator_auth`
