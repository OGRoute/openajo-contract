use soroban_sdk::{contracttype, Address};

#[contracttype]
#[derive(Clone)]
pub enum DataKey {
    /// Admin address — manages the reporter allow-list. Instance storage.
    Admin,
    /// Proposed next admin awaiting acceptance — instance storage.
    PendingAdmin,
    /// Configured record TTL in ledgers, applied to reputation records on
    /// write and on read-refresh. Absent = the default long TTL window.
    /// Instance storage.
    RecordTtl,
    /// Contracts allowed to report outcomes. Persistent storage.
    Reporter(Address),
    /// Legacy member reputation (v1, no timestamps). Persistent storage.
    Rep(Address),
    /// Member reputation with timestamps (v2). Persistent storage.
    RepV2(Address),
    /// Number of history records written for a member (#226). Absent = 0.
    /// Persistent storage.
    HistLen(Address),
    /// One history record by (member, 0-based index) in insertion order
    /// (#226). Persistent storage.
    HistRec(Address, u32),
    Decay,
    Weighted(Address),
    StakeConfig,
    Stake(Address),
}

/// Which outcome a [`ReputationRecord`] records.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// A cleanly completed circle, from `report_completion`.
    Completed,
    /// A default, from `report_default`.
    Defaulted,
}

/// One recorded outcome, appended on every report so a member's history can
/// be read back in order instead of only as counters (#226).
///
/// `correct` does not append a record: it fixes the aggregate counters in
/// [`Reputation`], so after a correction the history and the counters can
/// legitimately disagree.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationRecord {
    pub outcome: Outcome,
    /// The reporting circle's id (0 when the reporter has none).
    pub context: u64,
    /// Ledger timestamp (seconds) when the outcome was reported.
    pub at: u64,
}

/// Legacy record shape, kept for in-place migration when `get_reputation` reads
/// a `Rep` key that has not yet been upgraded.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReputationV1 {
    pub completed: u32,
    pub defaulted: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reputation {
    pub completed: u32,
    pub defaulted: u32,
    /// Unix timestamp (seconds) of the most recent completion, or `None`.
    pub last_completed_at: Option<u64>,
    /// Unix timestamp (seconds) of the most recent default, or `None`.
    pub last_defaulted_at: Option<u64>,
}

impl From<ReputationV1> for Reputation {
    fn from(v1: ReputationV1) -> Self {
        Reputation {
            completed: v1.completed,
            defaulted: v1.defaulted,
            last_completed_at: None,
            last_defaulted_at: None,
        }
    }
}
