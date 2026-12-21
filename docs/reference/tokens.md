# Token requirements

A circle runs in one token, given as a contract address. Both a Stellar Asset
Contract (SAC) and a custom Soroban token work;
`contracts/circle/src/test_token_auth.rs` runs the circle against each.

## What the token must do

* Expose `transfer(from, to, amount)` and `balance(id)` with the
  [SEP-41](https://github.com/stellar/stellar-protocol/blob/master/ecosystem/sep-0041.md)
  signatures. The circle moves funds with `transfer` only: it never uses
  `approve` or `transfer_from`, so members grant no allowances.
* Call `from.require_auth()` inside `transfer`.
* Move exactly `amount`. The circle accounts for deposits and contributions by
  their nominal value, so **fee-on-transfer and rebasing tokens are not
  supported**: the contract would owe more or less than it holds.
* Let both accounts and contracts hold balances, and not block transfers to the
  circle or its members. A frozen or deauthorized holder makes the transaction
  that pays them fail.

## Authorization

A payment into the circle (`create_circle` and `join` with a deposit,
`contribute`) needs one auth entry from the payer: the circle call, with the
token `transfer` nested under it. Wallets get this tree from transaction
simulation. Payments out of the circle are authorized by the circle contract
itself, so recipients sign nothing.

Raw amounts are in the token's smallest unit; read `decimals()` to display them.
