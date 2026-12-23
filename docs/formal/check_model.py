#!/usr/bin/env python3
"""Exhaustive check of the CircleLifecycle.tla transition system.

TLC needs a JVM; this is a line-by-line Python port of the same actions for
environments without one. It enumerates every reachable state and checks the
invariants, the action properties, and a progress argument for the liveness
properties (see the notes at the bottom). Usage: python check_model.py
"""
import itertools
import sys
from collections import deque

ADDRS = (1, 2, 3)
CREATOR = 1
SIZE, C, D = 3, 2, 3


def run(max_misses, has_deadline):
    def initial():
        dep = tuple(D if a == CREATOR else 0 for a in ADDRS)
        z = (False,) * 3
        return ("Open", (CREATOR,), dep, z, z, z, z, (0,) * 3, False, False, D, 0, 0)

    def active(s, a):
        _, order, _, rcv, dfl, ext, *_ = s
        return a in order and not dfl[a - 1] and not ext[a - 1]

    def put(t, i, v):
        return t[: i - 1] + (v,) + t[i:]

    def recipient(s, act, rcv):
        for m in s[1]:
            if m in act and not rcv[m - 1]:
                return m
        return None

    def steps(s):
        (st, order, dep, rcv, dfl, ext, paid, mis, late, jc, bal, car, strd) = s
        out = []
        act = [a for a in ADDRS if active(s, a)]
        if st == "Open":
            if not jc:
                for m in ADDRS:
                    if m not in order and len(order) < SIZE:
                        no = order + (m,)
                        out.append(("Join", ("Active" if len(no) == SIZE else "Open", no, put(dep, m, D), rcv, dfl, ext, paid, mis, late, jc, bal + D, car, strd)))
            for m in order:
                if m != CREATOR:
                    out.append(("Leave", (st, tuple(x for x in order if x != m), put(dep, m, 0), rcv, dfl, ext, paid, mis, late, jc, bal - dep[m - 1], car, strd)))
            closed = ("Cancelled", order, (0,) * 3, rcv, dfl, ext, paid, mis, late, jc, bal - sum(dep[m - 1] for m in order), car, strd)
            out.append(("Cancel", closed))
            if jc:
                out.append(("Expire", closed))
            if has_deadline and not jc:
                out.append(("JoinDeadlinePasses", (st, order, dep, rcv, dfl, ext, paid, mis, late, True, bal, car, strd)))
        if st == "Active":
            for m in act:
                if not paid[m - 1]:
                    out.append(("Contribute", (st, order, dep, rcv, dfl, ext, put(paid, m, True), mis, late, jc, bal + C, car, strd)))
            if not late:
                out.append(("CycleDeadlinePasses", (st, order, dep, rcv, dfl, ext, paid, mis, True, jc, bal, car, strd)))
            if late or all(paid[m - 1] for m in act):
                missed = [m for m in act if not paid[m - 1]]
                payers = [m for m in act if paid[m - 1]]
                slash = {m: min(dep[m - 1], C) for m in missed}
                new_def = [m for m in missed if slash[m] < C]
                new_exit = [m for m in missed if m not in new_def and max_misses > 0 and mis[m - 1] + 1 >= max_misses]
                refund = {m: dep[m - 1] - slash[m] for m in new_exit}
                dep1 = list(dep)
                for m in missed:
                    dep1[m - 1] -= slash[m]
                for m in new_exit:
                    dep1[m - 1] -= refund[m]
                act1 = [m for m in act if m not in new_def and m not in new_exit]
                tot_slash = sum(slash.values())
                pot = car + C * len(payers) + tot_slash
                r = recipient(s, act1, rcv)
                rcv1 = rcv if r is None else put(rcv, r, True)
                done = all(rcv1[m - 1] for m in act1)
                lost = car if (r is None and not payers and tot_slash == 0) else 0
                mis1 = tuple(mis[i] + (1 if (i + 1) in missed else 0) for i in range(3))
                dfl1 = tuple(dfl[i] or (i + 1) in new_def for i in range(3))
                ext1 = tuple(ext[i] or (i + 1) in new_exit for i in range(3))
                if done:
                    dep2 = tuple(0 if (i + 1) in act1 else dep1[i] for i in range(3))
                    nb = bal - (pot - lost) - sum(refund.values()) - sum(dep1[m - 1] for m in act1)
                    nst = "Completed"
                else:
                    dep2, nb, nst = tuple(dep1), bal - (pot - lost) - sum(refund.values()), "Active"
                out.append(("Settle", (nst, order, dep2, rcv1, dfl1, ext1, (False,) * 3, mis1, False, jc, nb, 0, strd + lost)))
            if not late:
                payers = [m for m in act if paid[m - 1]]
                car1 = car + C * len(payers)
                r = recipient(s, act, rcv)
                rcv1 = rcv if r is None else put(rcv, r, True)
                done = r is not None and all(rcv1[m - 1] for m in act)
                if done:
                    dep2 = tuple(0 if (i + 1) in act else dep[i] for i in range(3))
                    out.append(("ForceSkip", ("Completed", order, dep2, rcv1, dfl, ext, (False,) * 3, mis, False, jc, bal - car1 - sum(dep[m - 1] for m in act), 0, strd)))
                else:
                    out.append(("ForceSkip", ("Active", order, dep, rcv1, dfl, ext, (False,) * 3, mis, False, jc, bal, car1, strd)))
        return out

    def invariants(s):
        (st, order, dep, rcv, dfl, ext, paid, mis, late, jc, bal, car, strd) = s
        act = [a for a in ADDRS if active(s, a)]
        assert bal == sum(dep) + C * sum(paid) + car + strd, ("Solvent", s)
        assert bal >= 0, ("negative balance", s)
        if st in ("Completed", "Cancelled"):
            assert bal == strd, ("ClosedHoldsNothing", s)
        if st == "Active":
            assert len(order) == SIZE and any(not rcv[m - 1] for m in act), ("ActiveOwesSomeone", s)
        if st == "Completed":
            assert len(order) == SIZE
        if st == "Open":
            assert len(order) < SIZE

    init = initial()
    seen = {init: []}
    queue = deque([init])
    edges = {}
    while queue:
        s = queue.popleft()
        invariants(s)
        succ = steps(s)
        edges[s] = [t for _, t in succ]
        for name, t in succ:
            # Action properties.
            assert not (s[0] in ("Completed", "Cancelled") and t[0] != s[0]), "terminal moved"
            assert not (t[0] == "Cancelled" and s[0] != "Open"), "cancel outside Open"
            assert not (t[0] == "Completed" and s[0] != "Active"), "complete outside Active"
            assert not (t[0] == "Open" and s[0] != "Open"), "reopened"
            for i in range(3):
                assert not (s[3][i] and not t[3][i]), "received reverted"
                assert not (s[4][i] and not t[4][i]) and not (s[5][i] and not t[5][i]), "default reverted"
            if t not in seen:
                seen[t] = []
                queue.append(t)

    # Liveness. Every Active state has CycleDeadlinePasses or Settle enabled
    # (late is false or true), so weak fairness of those keeps it moving; it
    # then suffices that the Active-only subgraph has no cycle, so no fair
    # behaviour can stay in Active forever. Likewise Open with a deadline.
    for status in ("Active", "Open"):
        if status == "Open" and not has_deadline:
            continue
        nodes = [s for s in edges if s[0] == status]
        color = {}
        for root in nodes:
            stack = [(root, iter(edges[root]))]
            color[root] = 1
            while stack:
                n, it = stack[-1]
                for t in it:
                    if t[0] != status:
                        continue
                    if color.get(t) == 1:
                        # In Open, the Join/Leave pair can cycle; progress there
                        # relies on JoinDeadlinePasses (WF), after which joins stop.
                        if status == "Open" and not (n[9] and t[9]):
                            continue
                        raise AssertionError(("cycle within " + status, n, t))
                    if t not in color:
                        color[t] = 1
                        stack.append((t, iter(edges[t])))
                        break
                else:
                    color[n] = 2
                    stack.pop()
    return len(seen), sum(1 for s in seen if s[0] == "Completed"), sum(1 for s in seen if s[0] == "Cancelled")


if __name__ == "__main__":
    for mm in (0, 1, 2):
        for dl in (True, False):
            n, comp, canc = run(mm, dl)
            print(f"MaxMisses={mm} HasDeadline={dl}: {n} states, {comp} completed, {canc} cancelled: all checks pass")
    sys.exit(0)
