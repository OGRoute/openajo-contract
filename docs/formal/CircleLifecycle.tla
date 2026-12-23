---------------------------- MODULE CircleLifecycle ----------------------------
(***************************************************************************)
(* One circle of the `circle` contract: the status machine and the escrow  *)
(* accounting around it. See docs/design/formal-spec.md for how each       *)
(* action maps to a contract function and what is abstracted away.         *)
(*                                                                         *)
(* Abstractions: time is two flags (`late`, `joinClosed`); amounts are     *)
(* small naturals; the protocol fee and keeper reward only move value out  *)
(* of the pot and are left out; prepaid contributions are left out;        *)
(* reputation calls are not modelled.                                      *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS
    Addrs,          \* every address that may take part
    Creator,        \* the creator, a member of Addrs
    Size,           \* members needed to activate (>= 2)
    Contribution,   \* per member per cycle (> 0)
    Deposit,        \* flat bond escrowed at join (>= 0)
    MaxMisses,      \* misses before a member is exited; 0 = no limit
    HasDeadline     \* whether the circle has a join deadline

ASSUME /\ Creator \in Addrs
       /\ Size \in 2..Cardinality(Addrs)
       /\ Contribution \in Nat \ {0}
       /\ Deposit \in Nat /\ MaxMisses \in Nat
       /\ HasDeadline \in BOOLEAN

VARIABLES
    status,      \* "Open" | "Active" | "Completed" | "Cancelled"
    order,       \* members in join order, which is the payout order
    dep,         \* deposit_remaining per address
    received,    \* has been paid the pot
    defaulted,   \* deposit could not cover a missed contribution
    exited,      \* reached MaxMisses and was returned the rest of the deposit
    paid,        \* contributed to the current cycle
    misses,
    late,        \* the current cycle's deadline and grace have passed
    joinClosed,  \* the join deadline has passed
    bal,         \* tokens the contract holds for this circle
    carried,     \* contributions kept from a force-skipped cycle
    stranded     \* tokens that can never be paid out (see the notes)

vars == <<status, order, dep, received, defaulted, exited, paid, misses,
          late, joinClosed, bal, carried, stranded>>

Members == {order[i] : i \in DOMAIN order}
IsActive(m) == m \in Members /\ ~defaulted[m] /\ ~exited[m]
ActiveSet == {m \in Members : IsActive(m)}
Min(a, b) == IF a < b THEN a ELSE b

RECURSIVE SumOver(_, _)
SumOver(f, S) == IF S = {} THEN 0
                 ELSE LET x == CHOOSE y \in S : TRUE
                      IN f[x] + SumOver(f, S \ {x})

Remove(seq, m) == SelectSeq(seq, LAMBDA x : x # m)

TypeOK ==
    /\ status \in {"Open", "Active", "Completed", "Cancelled"}
    /\ order \in Seq(Addrs)
    /\ dep \in [Addrs -> 0..Deposit]
    /\ received \in [Addrs -> BOOLEAN]
    /\ defaulted \in [Addrs -> BOOLEAN]
    /\ exited \in [Addrs -> BOOLEAN]
    /\ paid \in [Addrs -> BOOLEAN]
    /\ misses \in [Addrs -> Nat]
    /\ late \in BOOLEAN /\ joinClosed \in BOOLEAN
    /\ bal \in Nat /\ carried \in Nat /\ stranded \in Nat

Init ==
    /\ status = "Open"
    /\ order = <<Creator>>
    /\ dep = [a \in Addrs |-> IF a = Creator THEN Deposit ELSE 0]
    /\ received = [a \in Addrs |-> FALSE]
    /\ defaulted = [a \in Addrs |-> FALSE]
    /\ exited = [a \in Addrs |-> FALSE]
    /\ paid = [a \in Addrs |-> FALSE]
    /\ misses = [a \in Addrs |-> 0]
    /\ late = FALSE /\ joinClosed = FALSE
    /\ bal = Deposit /\ carried = 0 /\ stranded = 0

(*********************************** Open ***********************************)

Join(m) ==
    /\ status = "Open" /\ ~joinClosed
    /\ m \notin Members /\ Len(order) < Size
    /\ order' = Append(order, m)
    /\ dep' = [dep EXCEPT ![m] = Deposit]
    /\ bal' = bal + Deposit
    /\ status' = IF Len(order) + 1 = Size THEN "Active" ELSE "Open"
    /\ UNCHANGED <<received, defaulted, exited, paid, misses, late,
                   joinClosed, carried, stranded>>

\* `leave` (by the member) and `remove_member` (by the creator) have the same
\* effect; the creator cannot be removed.
Leave(m) ==
    /\ status = "Open"
    /\ m \in Members /\ m # Creator
    /\ order' = Remove(order, m)
    /\ bal' = bal - dep[m]
    /\ dep' = [dep EXCEPT ![m] = 0]
    /\ UNCHANGED <<status, received, defaulted, exited, paid, misses, late,
                   joinClosed, carried, stranded>>

\* `cancel` (creator) and `expire` (anyone, after the join deadline).
CloseOpen ==
    /\ status = "Open"
    /\ status' = "Cancelled"
    /\ bal' = bal - SumOver(dep, Members)
    /\ dep' = [a \in Addrs |-> 0]
    /\ UNCHANGED <<order, received, defaulted, exited, paid, misses, late,
                   joinClosed, carried, stranded>>
Cancel == CloseOpen
Expire == joinClosed /\ CloseOpen

JoinDeadlinePasses ==
    /\ HasDeadline /\ status = "Open" /\ ~joinClosed
    /\ joinClosed' = TRUE
    /\ UNCHANGED <<status, order, dep, received, defaulted, exited, paid,
                   misses, late, bal, carried, stranded>>

(********************************** Active **********************************)

Contribute(m) ==
    /\ status = "Active" /\ IsActive(m) /\ ~paid[m]
    /\ paid' = [paid EXCEPT ![m] = TRUE]
    /\ bal' = bal + Contribution
    /\ UNCHANGED <<status, order, dep, received, defaulted, exited, misses,
                   late, joinClosed, carried, stranded>>

CycleDeadlinePasses ==
    /\ status = "Active" /\ ~late
    /\ late' = TRUE
    /\ UNCHANGED <<status, order, dep, received, defaulted, exited, paid,
                   misses, joinClosed, bal, carried, stranded>>

\* First active member who has not received, in payout order.
Recipient(act, rcv) ==
    LET idx == {i \in DOMAIN order : order[i] \in act /\ ~rcv[order[i]]}
    IN IF idx = {} THEN "none"
       ELSE order[CHOOSE i \in idx : \A j \in idx : i <= j]

\* `settle_cycle`: due when every active member has paid, or the deadline
\* plus grace has passed.
Settle ==
    /\ status = "Active"
    /\ late \/ \A m \in ActiveSet : paid[m]
    /\ LET missed   == {m \in ActiveSet : ~paid[m]}
           payers   == ActiveSet \ missed
           slash    == [m \in Addrs |-> IF m \in missed THEN Min(dep[m], Contribution) ELSE 0]
           newDef   == {m \in missed : slash[m] < Contribution}
           newExit  == {m \in missed \ newDef :
                           MaxMisses > 0 /\ misses[m] + 1 >= MaxMisses}
           refund   == [m \in Addrs |-> IF m \in newExit THEN dep[m] - slash[m] ELSE 0]
           dep1     == [m \in Addrs |-> dep[m] - slash[m] - refund[m]]
           act1     == ActiveSet \ newDef \ newExit
           pot      == carried + Contribution * Cardinality(payers) + SumOver(slash, Addrs)
           r        == Recipient(act1, received)
           rcv1     == IF r = "none" THEN received ELSE [received EXCEPT ![r] = TRUE]
           done     == \A m \in act1 : rcv1[m]
           \* With no recipient the pot goes back to the payers, or the slashes
           \* to the slashed members; only a carried pot with neither is left.
           lost     == IF r = "none" /\ Cardinality(payers) = 0 /\ SumOver(slash, Addrs) = 0
                       THEN carried ELSE 0
           depDone  == SumOver(dep1, act1)
       IN /\ misses' = [m \in Addrs |-> IF m \in missed THEN misses[m] + 1 ELSE misses[m]]
          /\ defaulted' = [m \in Addrs |-> defaulted[m] \/ m \in newDef]
          /\ exited' = [m \in Addrs |-> exited[m] \/ m \in newExit]
          /\ received' = rcv1
          /\ paid' = [a \in Addrs |-> FALSE]
          /\ carried' = 0
          /\ late' = FALSE
          /\ stranded' = stranded + lost
          /\ IF done
               THEN /\ status' = "Completed"
                    /\ dep' = [m \in Addrs |-> IF m \in act1 THEN 0 ELSE dep1[m]]
                    /\ bal' = bal - (pot - lost) - SumOver(refund, Addrs) - depDone
               ELSE /\ status' = "Active"
                    /\ dep' = dep1
                    /\ bal' = bal - (pot - lost) - SumOver(refund, Addrs)
          /\ UNCHANGED <<order, joinClosed>>

\* `force_skip_cycle` (admin, before the deadline): the cycle's contributions
\* are carried into the next pot and the next recipient forfeits their turn.
ForceSkip ==
    /\ status = "Active" /\ ~late
    /\ LET payers  == {m \in ActiveSet : paid[m]}
           carried1 == carried + Contribution * Cardinality(payers)
           r       == Recipient(ActiveSet, received)
           rcv1    == IF r = "none" THEN received ELSE [received EXCEPT ![r] = TRUE]
           done    == r # "none" /\ \A m \in ActiveSet : rcv1[m]
           dist    == IF done THEN carried1 ELSE 0
           depDone == SumOver(dep, ActiveSet)
       IN /\ received' = rcv1
          /\ paid' = [a \in Addrs |-> FALSE]
          /\ late' = FALSE
          /\ IF done
               THEN /\ status' = "Completed"
                    /\ carried' = 0
                    /\ dep' = [m \in Addrs |-> IF m \in ActiveSet THEN 0 ELSE dep[m]]
                    /\ bal' = bal - dist - depDone
               ELSE /\ status' = "Active"
                    /\ carried' = carried1
                    /\ dep' = dep
                    /\ bal' = bal
          /\ UNCHANGED <<order, defaulted, exited, misses, joinClosed, stranded>>

Terminal == status \in {"Completed", "Cancelled"} /\ UNCHANGED vars

Next ==
    \/ \E m \in Addrs : Join(m) \/ Leave(m) \/ Contribute(m)
    \/ Cancel \/ Expire \/ JoinDeadlinePasses
    \/ CycleDeadlinePasses \/ Settle \/ ForceSkip
    \/ Terminal

\* Progress needs the clock to run and a due cycle to be settled; members
\* are free not to contribute, and the creator is free never to cancel.
Fairness == /\ WF_vars(CycleDeadlinePasses)
            /\ WF_vars(Settle)
            /\ WF_vars(JoinDeadlinePasses)
            /\ WF_vars(Expire)

Spec == Init /\ [][Next]_vars /\ Fairness

(********************************* Properties *******************************)

\* Escrow equals what the contract owes members, whatever the state.
Solvent ==
    bal = SumOver(dep, Addrs) + Contribution * Cardinality({m \in Addrs : paid[m]})
          + carried + stranded

\* A finished circle holds nothing but the documented stranded edge.
ClosedHoldsNothing == status \in {"Completed", "Cancelled"} => bal = stranded

\* The circle has a full roster exactly when it has left Open (cancelled
\* circles may have any roster).
RosterMatchesStatus ==
    /\ status = "Active" => Len(order) = Size
    /\ status = "Completed" => Len(order) = Size
    /\ status = "Open" => Len(order) < Size

\* An Active circle still owes a payout to somebody.
ActiveOwesSomeone == status = "Active" => \E m \in ActiveSet : ~received[m]

\* Paying a member never un-pays them, and a finished circle never moves.
ReceivedIsMonotone == [][\A a \in Addrs : received[a] => received'[a]]_vars
TerminalIsAbsorbing ==
    [][status \in {"Completed", "Cancelled"} => status' = status]_vars
CancelOnlyFromOpen == [][status' = "Cancelled" => status = "Open" \/ status = "Cancelled"]_vars
CompleteOnlyFromActive ==
    [][status' = "Completed" => status = "Active" \/ status = "Completed"]_vars
NoReopening == [][status' = "Open" => status = "Open"]_vars
DefaultIsPermanent == [][\A a \in Addrs : (defaulted[a] => defaulted'[a])
                                       /\ (exited[a] => exited'[a])]_vars

\* Liveness: an Active circle finishes; an Open circle with a join deadline
\* is eventually Active or Cancelled.
ActiveFinishes == (status = "Active") ~> (status = "Completed")
OpenResolves == HasDeadline => ((status = "Open") ~> (status # "Open"))

THEOREM Spec => [](TypeOK /\ Solvent /\ ClosedHoldsNothing
                  /\ RosterMatchesStatus /\ ActiveOwesSomeone)
THEOREM Spec => ReceivedIsMonotone /\ TerminalIsAbsorbing /\ CancelOnlyFromOpen
                /\ CompleteOnlyFromActive /\ NoReopening /\ DefaultIsPermanent
THEOREM Spec => ActiveFinishes /\ OpenResolves
=============================================================================
