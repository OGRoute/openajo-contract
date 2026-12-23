use soroban_sdk::{contracterror, log, panic_with_error, Address, Env, Symbol};

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// Raised by `set_reporter`, `correct` and `get_admin` before `initialize`.
    NotInitialized = 1,
    /// Raised by `initialize` when it has already been called.
    AlreadyInitialized = 2,
    /// Raised by `set_reporter` when the `admin` argument is not the stored admin.
    NotAdmin = 3,
    /// Raised by `report_completion` and `report_default` when `reporter` is not on the allow-list.
    NotReporter = 4,
    /// Raised by `get_reputations` when given more than `MAX_BATCH` (50) members.
    BatchTooLarge = 5,
    /// Raised by `set_reporter` when `reporter` is a plain account instead of a contract.
    NotContractAddress = 6,
    /// Raised by `set_decay` when `retained_bps` is above 10_000 (100%).
    InvalidDecay = 7,
    /// Raised by `configure_staking` for a `unit` that is not positive, by
    /// `stake` for an amount that is not positive or overflows the balance, and
    /// by `unstake` for an amount that is not positive or exceeds the balance.
    InvalidAmount = 8,
    /// Raised by `stake` and `unstake` before `configure_staking` has run.
    StakingDisabled = 9,
    /// Raised by `configure_staking` when staking is already configured.
    StakeConfigured = 10,
    /// Raised by `unstake` while the member's stake is still locked.
    StakeLocked = 11,
    /// Raised by `accept_admin` when there is no pending admin or when the
    /// caller is not the proposed admin (#33).
    NotPendingAdmin = 12,
    /// An attestation's payload or signature does not verify (#354).
    InvalidAttestation = 13,
    /// The attestation is past its expiry ledger (#354).
    AttestationExpired = 14,
    /// No attestor public key has been configured (#354).
    AttestorKeyNotSet = 15,
    /// The attestation time-to-live is zero or out of range (#354).
    InvalidAttestationTtl = 16,
    /// The tier thresholds are not strictly increasing (#353).
    InvalidTierThresholds = 17,
    /// A member was listed as its own co-member (#355).
    SameCoMember = 18,
    /// The social-graph counter would overflow (#355).
    SocialGraphOverflow = 19,
    /// The social-graph record is missing an expected entry (#355).
    SocialGraphIncomplete = 20,
}

impl Error {
    /// Every variant, in code order. A test fails if a variant is missing here.
    pub const ALL: [Error; 20] = [
        Error::NotInitialized,
        Error::AlreadyInitialized,
        Error::NotAdmin,
        Error::NotReporter,
        Error::BatchTooLarge,
        Error::NotContractAddress,
        Error::InvalidDecay,
        Error::InvalidAmount,
        Error::StakingDisabled,
        Error::StakeConfigured,
        Error::StakeLocked,
        Error::NotPendingAdmin,
        Error::InvalidAttestation,
        Error::AttestationExpired,
        Error::AttestorKeyNotSet,
        Error::InvalidAttestationTtl,
        Error::InvalidTierThresholds,
        Error::SameCoMember,
        Error::SocialGraphOverflow,
        Error::SocialGraphIncomplete,
    ];

    /// The numeric code a failed call reports as `Error(Contract, #code)`.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The error with this code, if there is one.
    pub fn from_code(code: u32) -> Option<Error> {
        Self::ALL.into_iter().find(|e| e.code() == code)
    }

    /// A short, human-readable explanation, for logs, monitoring and SDKs.
    /// Branch on the code, not on this text: the wording may improve.
    pub const fn message(self) -> &'static str {
        match self {
            Error::NotInitialized => "the contract has not been initialized",
            Error::AlreadyInitialized => "the contract is already initialized",
            Error::NotAdmin => "only the admin can do this",
            Error::NotReporter => "the caller is not an allowed reporter",
            Error::BatchTooLarge => "too many members in one batch",
            Error::NotContractAddress => "a reporter must be a contract, not an account",
            Error::InvalidDecay => "the decay must be between 0 and 10000 basis points",
            Error::InvalidAmount => {
                "the amount is not positive, or is more than the balance allows"
            }
            Error::StakingDisabled => "staking has not been configured",
            Error::StakeConfigured => "staking is already configured",
            Error::StakeLocked => "the stake is still locked",
            Error::NotPendingAdmin => {
                "there is no pending admin, or the caller is not the proposed admin"
            }
            Error::InvalidAttestation => "the attestation payload or signature is invalid",
            Error::AttestationExpired => "the attestation has expired",
            Error::AttestorKeyNotSet => "the attestor key has not been set",
            Error::InvalidAttestationTtl => "the attestation lifetime is out of range",
            Error::InvalidTierThresholds => "the tier thresholds are not strictly increasing",
            Error::SameCoMember => "a member cannot be its own co-member",
            Error::SocialGraphOverflow => "the social-graph counter would overflow",
            Error::SocialGraphIncomplete => "the social-graph record is incomplete",
        }
    }
}

/// Raises `error`, after writing where it happened and for whom to the
/// diagnostic log (compiled out of the release build). See `circle::errors::fail`.
pub fn fail(env: &Env, error: Error, site: &'static str, member: Option<&Address>) -> ! {
    log!(
        env,
        "contract error: code, message, function, member",
        error.code(),
        soroban_sdk::String::from_str(env, error.message()),
        Symbol::new(env, site),
        member.cloned()
    );
    panic_with_error!(env, error)
}

#[cfg(test)]
mod tests {
    use super::Error;
    use std::collections::BTreeSet;
    use std::{format, string::String, vec::Vec};

    #[test]
    fn every_error_has_a_unique_code() {
        let codes: BTreeSet<u32> = Error::ALL.iter().map(|e| e.code()).collect();
        assert_eq!(codes.len(), Error::ALL.len(), "two errors share a code");
        assert!(!codes.contains(&0), "0 is not a valid contract error code");
    }

    #[test]
    fn all_lists_every_variant() {
        for code in 0..=255u32 {
            let decoded = Error::try_from(soroban_sdk::Error::from_contract_error(code)).ok();
            assert_eq!(
                decoded,
                Error::from_code(code),
                "code {code}: the enum and `Error::ALL` disagree"
            );
        }
    }

    #[test]
    fn every_error_has_a_distinct_message() {
        let messages: BTreeSet<&str> = Error::ALL.iter().map(|e| e.message()).collect();
        assert_eq!(messages.len(), Error::ALL.len());
        assert!(Error::ALL.iter().all(|e| e.message().len() > 10));
    }

    #[test]
    fn the_documented_table_matches_the_enum() {
        let docs = include_str!("../../../docs/reference/errors.md");
        let mut table = BTreeSet::new();
        let mut in_section = false;
        for line in docs.lines() {
            if line.starts_with("## ") {
                in_section = line.trim() == "## `reputation`";
                continue;
            }
            if !in_section {
                continue;
            }
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            if cells.len() > 3 {
                if let Ok(code) = cells[1].parse::<u32>() {
                    table.insert((code, String::from(cells[2].trim_matches('`'))));
                }
            }
        }
        let actual: BTreeSet<(u32, String)> = Error::ALL
            .iter()
            .map(|e| (e.code(), format!("{e:?}")))
            .collect();
        assert_eq!(table, actual, "docs/reference/errors.md is out of date");
    }
}
