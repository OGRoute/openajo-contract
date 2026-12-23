//! The circle against both kinds of token (#340): a Stellar Asset Contract and
//! a custom SEP-41 style contract. The circle only calls `transfer`, so each
//! payment in must appear as a `transfer` sub-invocation under the payer.
#![cfg(test)]

use crate::{types::CircleStatus, CircleContract, CircleContractClient};
use soroban_sdk::{
    contract, contractimpl, contracttype,
    testutils::{Address as _, AuthorizedFunction, AuthorizedInvocation, MockAuth, MockAuthInvoke},
    token::{StellarAssetClient, TokenClient},
    Address, Env, IntoVal, Symbol, Val, Vec,
};

use crate::test_utils::{CONTRIB, DEPOSIT, PERIOD};

#[contracttype]
enum Key {
    Balance(Address),
}

/// The smallest custom token the circle can use.
#[contract]
struct CustomToken;

#[contractimpl]
impl CustomToken {
    pub fn mint(env: Env, to: Address, amount: i128) {
        let balance = Self::balance(env.clone(), to.clone());
        env.storage()
            .persistent()
            .set(&Key::Balance(to), &(balance + amount));
    }

    pub fn balance(env: Env, id: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&Key::Balance(id))
            .unwrap_or(0)
    }

    pub fn transfer(env: Env, from: Address, to: Address, amount: i128) {
        from.require_auth();
        let balance = Self::balance(env.clone(), from.clone());
        assert!(amount >= 0 && balance >= amount, "insufficient balance");
        env.storage()
            .persistent()
            .set(&Key::Balance(from), &(balance - amount));
        Self::mint(env, to, amount);
    }
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Sac,
    Custom,
}

const KINDS: [Kind; 2] = [Kind::Sac, Kind::Custom];

struct Setup<'a> {
    env: Env,
    client: CircleContractClient<'a>,
    token: TokenClient<'a>,
    members: [Address; 3],
}

fn setup<'a>(kind: Kind) -> Setup<'a> {
    let env = Env::default();
    env.mock_all_auths();
    let admin = Address::generate(&env);

    let rep_id = env.register(reputation::ReputationContract, ());
    let rep = reputation::ReputationContractClient::new(&env, &rep_id);
    rep.initialize(&admin);

    let circle_id = env.register(CircleContract, ());
    let client = CircleContractClient::new(&env, &circle_id);
    client.initialize(&admin, &rep_id);
    rep.set_reporter(&admin, &circle_id, &true);

    let token = match kind {
        Kind::Sac => env
            .register_stellar_asset_contract_v2(admin.clone())
            .address(),
        Kind::Custom => env.register(CustomToken, ()),
    };
    let members = [
        Address::generate(&env),
        Address::generate(&env),
        Address::generate(&env),
    ];
    for m in members.iter() {
        match kind {
            Kind::Sac => StellarAssetClient::new(&env, &token).mint(m, &1_000),
            Kind::Custom => CustomTokenClient::new(&env, &token).mint(m, &1_000),
        }
    }

    Setup {
        token: TokenClient::new(&env, &token),
        env,
        client,
        members,
    }
}

fn create(s: &Setup) -> u32 {
    s.client.create_circle(
        &s.members[0],
        &s.token.address,
        &CONTRIB,
        &DEPOSIT,
        &3,
        &PERIOD,
        &None,
        &0,
        &false,
        &false,
        &0u32,
    )
}

/// The single auth entry expected for a member paying `amount` into the circle.
fn paying_auth(
    s: &Setup,
    member: &Address,
    fn_name: &str,
    args: Vec<Val>,
    amount: i128,
) -> (Address, AuthorizedInvocation) {
    let transfer = AuthorizedInvocation {
        function: AuthorizedFunction::Contract((
            s.token.address.clone(),
            Symbol::new(&s.env, "transfer"),
            (member.clone(), s.client.address.clone(), amount).into_val(&s.env),
        )),
        sub_invocations: std::vec![],
    };
    (
        member.clone(),
        AuthorizedInvocation {
            function: AuthorizedFunction::Contract((
                s.client.address.clone(),
                Symbol::new(&s.env, fn_name),
                args,
            )),
            sub_invocations: std::vec![transfer],
        },
    )
}

#[test]
fn full_lifecycle_pays_out_and_empties_the_circle() {
    for kind in KINDS {
        let s = setup(kind);
        let id = create(&s);
        s.client.join(&id, &s.members[1]);
        s.client.join(&id, &s.members[2]);

        for _cycle in 0..3 {
            for m in s.members.iter() {
                s.client.contribute(&id, m);
            }
            s.client.settle_cycle(&id, &s.members[0]);
        }

        assert_eq!(s.client.get_circle(&id).status, CircleStatus::Completed);
        for m in s.members.iter() {
            assert_eq!(s.token.balance(m), 1_000, "{kind:?}");
        }
        assert_eq!(s.token.balance(&s.client.address), 0, "{kind:?}");
    }
}

#[test]
fn join_and_contribute_authorize_the_token_transfer() {
    for kind in KINDS {
        let s = setup(kind);
        let id = create(&s);
        let b = &s.members[1];

        s.client.join(&id, b);
        assert_eq!(
            s.env.auths(),
            std::vec![paying_auth(
                &s,
                b,
                "join",
                (id, b.clone()).into_val(&s.env),
                DEPOSIT
            )],
            "{kind:?}"
        );

        s.client.join(&id, &s.members[2]);
        s.client.contribute(&id, b);
        assert_eq!(
            s.env.auths(),
            std::vec![paying_auth(
                &s,
                b,
                "contribute",
                (id, b.clone()).into_val(&s.env),
                CONTRIB
            )],
            "{kind:?}"
        );
    }
}

#[test]
fn signing_the_call_without_the_transfer_is_rejected() {
    for kind in KINDS {
        let s = setup(kind);
        let id = create(&s);
        let b = &s.members[1];

        let result = s
            .client
            .mock_auths(&[MockAuth {
                address: b,
                invoke: &MockAuthInvoke {
                    contract: &s.client.address,
                    fn_name: "join",
                    args: (id, b.clone()).into_val(&s.env),
                    sub_invokes: &[],
                },
            }])
            .try_join(&id, b);

        assert!(result.is_err(), "{kind:?}");
        assert_eq!(s.token.balance(b), 1_000, "{kind:?}");
    }
}
