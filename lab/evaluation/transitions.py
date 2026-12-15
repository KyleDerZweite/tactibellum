"""Strict offline multi-round transition verifier for build 2386 corpus archives.

Verifies recorded paired actions, reactor HP continuity, supply/income/carry
accounting, unit XP/level continuity, unit unlock monotonicity, and terminal
continuity across consecutive rounds of each 1v1 battle.

Rejects unknown schema/mode/projection/action/status/outcome values and
surfaces observability gaps as explicit promotion blockers.
"""

from __future__ import annotations

import gzip
import json
import math
import pathlib
from collections import Counter, defaultdict
from typing import Any

TARGET_BUILD = "2386"
SUPPORTED_SCHEMA = 1
SUPPORTED_MODE = "1v1"
EXPECTED_SEATS = ("0", "1")

KNOWN_PROJECTIONS = frozenset(
    {
        "replay",
        "cross_build",
        "reconstructed",
        "snapshot",
        "unavailable",
        "concession",
        "incomplete",
        "missing_layout",
        "unsupported_mode",
        "missing_army",
    }
)

KNOWN_ACTION_KINDS = frozenset(
    {
        "move",
        "item",
        "device",
        "buy",
        "unlock",
        "upgrade",
        "tech",
        "tower",
        "spell",
        "reinforcement",
        "undo",
        "finish",
        "sell",
        "equip",
        "redeploy",
        "field_recovery",
        "specialist",
        "card",
        "surrender",
        "concede",
    }
)

KNOWN_UNIT_STATUSES = frozenset(
    {
        "existing",
        "new",
        "moved",
        "teched",
        "upgraded",
        "sold",
        "destroyed",
    }
)

KNOWN_OUTCOME_RESULTS = frozenset({"win", "lose", "draw"})

MAX_SAMPLES_PER_CATEGORY = 25


def _open_jsonl(path: pathlib.Path):
    if path.suffix == ".gz":
        return gzip.open(path, "rt", encoding="utf-8")
    return path.open("r", encoding="utf-8")


def _is_finite_number(value: Any) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def _outcome_by_player(outcome: Any) -> dict[str, dict[str, Any]]:
    if not isinstance(outcome, dict):
        return {}
    players = outcome.get("players")
    if not isinstance(players, list):
        return {}
    result: dict[str, dict[str, Any]] = {}
    for entry in players:
        if isinstance(entry, dict) and entry.get("player_id") is not None:
            result[str(entry["player_id"])] = entry
    return result


class _IssueTracker:
    """Collects bounded, JSON-serializable samples and exact counts by code."""

    def __init__(self, max_samples: int = MAX_SAMPLES_PER_CATEGORY) -> None:
        self._max_samples = max_samples
        self.counts: Counter[str] = Counter()
        self.samples: dict[str, list[dict[str, Any]]] = defaultdict(list)

    def add(self, code: str, **details: Any) -> None:
        self.counts[code] += 1
        bucket = self.samples[code]
        if len(bucket) < self._max_samples:
            bucket.append(details)

    def total(self) -> int:
        return sum(self.counts.values())

    def to_list(self) -> list[dict[str, Any]]:
        return [
            {
                "code": code,
                "count": self.counts[code],
                "samples": self.samples[code],
            }
            for code in sorted(self.counts)
        ]


def _make_check_bucket() -> dict[str, int]:
    return {
        "checked": 0,
        "passed": 0,
        "failed": 0,
        "unobservable": 0,
    }


def _verify_round_row(
    row: dict[str, Any],
    battle_id: str,
    round_num: int,
    unknowns: _IssueTracker,
    violations: _IssueTracker,
    gaps: _IssueTracker,
    checks: dict[str, dict[str, int]],
) -> None:
    projection = row.get("projection")
    if not isinstance(projection, str) or projection not in KNOWN_PROJECTIONS:
        unknowns.add(
            "unknown_projection",
            battle=battle_id,
            round=round_num,
            value=projection,
        )

    snapshot = row.get("snapshot")
    if not isinstance(snapshot, dict):
        violations.add(
            "missing_snapshot",
            battle=battle_id,
            round=round_num,
        )
        return

    snap_round = snapshot.get("round_number")
    if snap_round != round_num:
        violations.add(
            "round_number_mismatch",
            battle=battle_id,
            round=round_num,
            snapshot_round_number=snap_round,
        )

    players = snapshot.get("players")
    if not isinstance(players, dict):
        violations.add(
            "missing_players_map",
            battle=battle_id,
            round=round_num,
        )
        return

    extra_seats = sorted(set(players.keys()) - set(EXPECTED_SEATS))
    if extra_seats:
        unknowns.add(
            "unknown_player_seat",
            battle=battle_id,
            round=round_num,
            seats=extra_seats,
        )

    missing_seats = [seat for seat in EXPECTED_SEATS if seat not in players]
    if missing_seats:
        violations.add(
            "missing_player_seat",
            battle=battle_id,
            round=round_num,
            missing_seats=missing_seats,
        )

    # 1. Recorded paired actions check (per round).
    checks["paired_actions"]["checked"] += 1
    paired_actions_ok = True
    if missing_seats:
        paired_actions_ok = False
    else:
        for seat in EXPECTED_SEATS:
            player = players[seat]
            if not isinstance(player, dict):
                violations.add(
                    "invalid_player_object",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                )
                paired_actions_ok = False
                continue

            actions = player.get("actions")
            if not isinstance(actions, list):
                violations.add(
                    "missing_actions_list",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                )
                paired_actions_ok = False
                continue

            for idx, action in enumerate(actions):
                if not isinstance(action, dict):
                    violations.add(
                        "invalid_action_entry",
                        battle=battle_id,
                        round=round_num,
                        seat=seat,
                        action_index=idx,
                    )
                    paired_actions_ok = False
                    continue
                kind = action.get("kind")
                if not isinstance(kind, str) or kind not in KNOWN_ACTION_KINDS:
                    unknowns.add(
                        "unknown_action_kind",
                        battle=battle_id,
                        round=round_num,
                        seat=seat,
                        kind=kind,
                    )
                    paired_actions_ok = False

            # Validate units & statuses on this round.
            units = player.get("units")
            if not isinstance(units, list):
                violations.add(
                    "missing_units_list",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                )
            else:
                for unit in units:
                    if not isinstance(unit, dict):
                        violations.add(
                            "invalid_unit_entry",
                            battle=battle_id,
                            round=round_num,
                            seat=seat,
                        )
                        continue
                    status = unit.get("status")
                    if status is not None and (
                        not isinstance(status, str) or status not in KNOWN_UNIT_STATUSES
                    ):
                        unknowns.add(
                            "unknown_unit_status",
                            battle=battle_id,
                            round=round_num,
                            seat=seat,
                            status=status,
                        )

            # Validate supply fields present on this round.
            supply_spent = player.get("supply_spent")
            checkpoint_supply = player.get("checkpoint_supply")
            if not _is_finite_number(supply_spent) or supply_spent < 0:
                violations.add(
                    "invalid_supply_spent",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                    value=supply_spent,
                )
            if not _is_finite_number(checkpoint_supply) or checkpoint_supply < 0:
                violations.add(
                    "invalid_checkpoint_supply",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                    value=checkpoint_supply,
                )

    if paired_actions_ok:
        checks["paired_actions"]["passed"] += 1
    else:
        checks["paired_actions"]["failed"] += 1

    # 2. Within-round outcome consistency (HP before/after, result, damage).
    outcome = snapshot.get("outcome")
    if outcome is None:
        if projection == "replay":
            gaps.add(
                "missing_outcome",
                battle=battle_id,
                round=round_num,
                projection=projection,
            )
        return

    outcome_players = _outcome_by_player(outcome)
    if set(outcome_players.keys()) != set(EXPECTED_SEATS):
        violations.add(
            "outcome_seat_mismatch",
            battle=battle_id,
            round=round_num,
            seats=sorted(outcome_players.keys()),
        )
        return

    for seat in EXPECTED_SEATS:
        out_p = outcome_players[seat]
        res = out_p.get("result")
        if res is None and projection in ("concession", "incomplete"):
            continue
        if not isinstance(res, str) or res not in KNOWN_OUTCOME_RESULTS:
            unknowns.add(
                "unknown_outcome_result",
                battle=battle_id,
                round=round_num,
                seat=seat,
                result=res,
            )

        hp_before = out_p.get("reactor_hp_before")
        hp_after = out_p.get("reactor_hp_after")
        dmg_dealt = out_p.get("damage_dealt")
        if hp_after is None:
            gaps.add("missing_next_reactor_hp", battle=battle_id, round=round_num, seat=seat)
            continue
        if not (
            _is_finite_number(hp_before)
            and _is_finite_number(hp_after)
            and _is_finite_number(dmg_dealt)
        ):
            violations.add(
                "invalid_outcome_numbers",
                battle=battle_id,
                round=round_num,
                seat=seat,
            )
            continue

        if seat in players and isinstance(players[seat], dict):
            snap_hp = players[seat].get("reactor_hp")
            if snap_hp != hp_before:
                violations.add(
                    "outcome_hp_before_mismatch",
                    battle=battle_id,
                    round=round_num,
                    seat=seat,
                    snapshot_hp=snap_hp,
                    outcome_hp_before=hp_before,
                )

        if hp_after > hp_before:
            violations.add(
                "reactor_hp_increased_in_combat",
                battle=battle_id,
                round=round_num,
                seat=seat,
                hp_before=hp_before,
                hp_after=hp_after,
            )

    # Cross-seat damage check: damage dealt by seat A should equal HP lost by seat B
    # when HP does not clamp below 0 (or be >= HP lost if clamped at 0).
    for attacker, defender in (("0", "1"), ("1", "0")):
        att = outcome_players[attacker]
        dfn = outcome_players[defender]
        att_dmg = att.get("damage_dealt")
        dfn_before = dfn.get("reactor_hp_before")
        dfn_after = dfn.get("reactor_hp_after")
        if (
            _is_finite_number(att_dmg)
            and _is_finite_number(dfn_before)
            and _is_finite_number(dfn_after)
        ):
            hp_lost = dfn_before - dfn_after
            if dfn_after > 0 and att_dmg != hp_lost:
                violations.add(
                    "damage_hp_loss_mismatch",
                    battle=battle_id,
                    round=round_num,
                    attacker=attacker,
                    defender=defender,
                    damage_dealt=att_dmg,
                    hp_lost=hp_lost,
                )
            elif dfn_after <= 0 and att_dmg < hp_lost:
                violations.add(
                    "damage_hp_loss_mismatch",
                    battle=battle_id,
                    round=round_num,
                    attacker=attacker,
                    defender=defender,
                    damage_dealt=att_dmg,
                    hp_lost=hp_lost,
                )


def _verify_transition(
    battle_id: str,
    prev_row: dict[str, Any],
    next_row: dict[str, Any],
    violations: _IssueTracker,
    gaps: _IssueTracker,
    checks: dict[str, dict[str, int]],
) -> None:
    prev_round = prev_row["round"]
    next_round = next_row["round"]
    prev_snap = prev_row.get("snapshot") or {}
    next_snap = next_row.get("snapshot") or {}
    prev_players = prev_snap.get("players") or {}
    next_players = next_snap.get("players") or {}
    prev_outcome = _outcome_by_player(prev_snap.get("outcome"))

    for seat in EXPECTED_SEATS:
        p_prev = prev_players.get(seat)
        p_next = next_players.get(seat)
        if not isinstance(p_prev, dict) or not isinstance(p_next, dict):
            continue

        # 1. HP continuity: next_round.reactor_hp == prev_round.outcome.reactor_hp_after
        checks["hp_continuity"]["checked"] += 1
        out_prev = prev_outcome.get(seat)
        if out_prev is None or not _is_finite_number(out_prev.get("reactor_hp_after")):
            checks["hp_continuity"]["unobservable"] += 1
            gaps.add(
                "missing_outcome_for_hp_continuity",
                battle=battle_id,
                from_round=prev_round,
                to_round=next_round,
                seat=seat,
            )
        else:
            expected_hp = out_prev["reactor_hp_after"]
            actual_hp = p_next.get("reactor_hp")
            if actual_hp == expected_hp:
                checks["hp_continuity"]["passed"] += 1
            else:
                checks["hp_continuity"]["failed"] += 1
                violations.add(
                    "hp_continuity_mismatch",
                    battle=battle_id,
                    from_round=prev_round,
                    to_round=next_round,
                    seat=seat,
                    expected_hp=expected_hp,
                    actual_hp=actual_hp,
                )

        # 2. Supply / income / carry continuity.
        # Strict accounting requires carry_in + round_income - supply_spent == carry_out.
        # Schema 1 only records supply_spent and checkpoint_supply without income/carry_in.
        checks["supply_income_carry"]["checked"] += 1
        has_ledger = (
            _is_finite_number(p_next.get("round_income"))
            and _is_finite_number(p_prev.get("checkpoint_supply"))
            and _is_finite_number(p_next.get("supply_spent"))
            and _is_finite_number(p_next.get("checkpoint_supply"))
        )
        if not has_ledger:
            checks["supply_income_carry"]["unobservable"] += 1
            gaps.add(
                "supply_income_carry_unobservable",
                battle=battle_id,
                from_round=prev_round,
                to_round=next_round,
                seat=seat,
            )
        else:
            carry_in = p_prev["checkpoint_supply"]
            income = p_next["round_income"]
            spent = p_next["supply_spent"]
            carry_out = p_next["checkpoint_supply"]
            expected_carry_out = carry_in + income - spent
            if math.isclose(carry_out, expected_carry_out, abs_tol=1e-6):
                checks["supply_income_carry"]["passed"] += 1
            else:
                checks["supply_income_carry"]["failed"] += 1
                violations.add(
                    "supply_balance_mismatch",
                    battle=battle_id,
                    from_round=prev_round,
                    to_round=next_round,
                    seat=seat,
                    carry_in=carry_in,
                    round_income=income,
                    supply_spent=spent,
                    expected_carry_out=expected_carry_out,
                    actual_carry_out=carry_out,
                )

        # 3. XP & unit level continuity.
        checks["xp_and_level_continuity"]["checked"] += 1
        prev_units = {
            str(u["instance_id"]): u
            for u in (p_prev.get("units") or [])
            if isinstance(u, dict) and u.get("instance_id") is not None
        }
        next_units = {
            str(u["instance_id"]): u
            for u in (p_next.get("units") or [])
            if isinstance(u, dict) and u.get("instance_id") is not None
        }
        shared_ids = sorted(set(prev_units.keys()) & set(next_units.keys()))
        level_ok = True
        xp_observed = bool(shared_ids) and all(
            "xp" in prev_units[i] and "xp" in next_units[i] for i in shared_ids
        )
        xp_ok = True

        for uid in shared_ids:
            u_prev = prev_units[uid]
            u_next = next_units[uid]
            if u_prev.get("unit_id") != u_next.get("unit_id"):
                level_ok = False
                violations.add(
                    "unit_identity_changed",
                    battle=battle_id,
                    from_round=prev_round,
                    to_round=next_round,
                    seat=seat,
                    instance_id=uid,
                    prev_unit_id=u_prev.get("unit_id"),
                    next_unit_id=u_next.get("unit_id"),
                )
            lvl_prev = u_prev.get("level")
            lvl_next = u_next.get("level")
            if isinstance(lvl_prev, int) and isinstance(lvl_next, int):
                if lvl_next < lvl_prev:
                    level_ok = False
                    violations.add(
                        "unit_level_regression",
                        battle=battle_id,
                        from_round=prev_round,
                        to_round=next_round,
                        seat=seat,
                        instance_id=uid,
                        prev_level=lvl_prev,
                        next_level=lvl_next,
                    )
            if "xp" in u_prev and "xp" in u_next:
                xp_prev = u_prev.get("xp")
                xp_next = u_next.get("xp")
                if not (_is_finite_number(xp_prev) and _is_finite_number(xp_next)):
                    xp_ok = False
                    violations.add(
                        "invalid_unit_xp",
                        battle=battle_id,
                        from_round=prev_round,
                        to_round=next_round,
                        seat=seat,
                        instance_id=uid,
                    )
                elif xp_prev < 0 or xp_next < 0:
                    xp_ok = False
                    violations.add(
                        "negative_unit_xp",
                        battle=battle_id,
                        from_round=prev_round,
                        to_round=next_round,
                        seat=seat,
                        instance_id=uid,
                        prev_xp=xp_prev,
                        next_xp=xp_next,
                    )
                elif lvl_next == lvl_prev and xp_next < xp_prev:
                    xp_ok = False
                    violations.add(
                        "unit_xp_regression",
                        battle=battle_id,
                        from_round=prev_round,
                        to_round=next_round,
                        seat=seat,
                        instance_id=uid,
                        prev_xp=xp_prev,
                        next_xp=xp_next,
                    )

        if not level_ok or not xp_ok:
            checks["xp_and_level_continuity"]["failed"] += 1
        elif not xp_observed:
            checks["xp_and_level_continuity"]["unobservable"] += 1
            gaps.add(
                "unit_xp_unobservable",
                battle=battle_id,
                from_round=prev_round,
                to_round=next_round,
                seat=seat,
            )
        else:
            checks["xp_and_level_continuity"]["passed"] += 1

        # 4. Unlocks monotonicity continuity.
        checks["unlocks_continuity"]["checked"] += 1
        prev_unlocks = p_prev.get("unlocked_units")
        next_unlocks = p_next.get("unlocked_units")
        if not isinstance(prev_unlocks, list) or not isinstance(next_unlocks, list):
            checks["unlocks_continuity"]["failed"] += 1
            violations.add(
                "missing_unlocked_units_list",
                battle=battle_id,
                from_round=prev_round,
                to_round=next_round,
                seat=seat,
            )
        else:
            prev_set = {str(u) for u in prev_unlocks}
            next_set = {str(u) for u in next_unlocks}
            removed = sorted(prev_set - next_set)
            if removed:
                checks["unlocks_continuity"]["failed"] += 1
                violations.add(
                    "unlock_regression",
                    battle=battle_id,
                    from_round=prev_round,
                    to_round=next_round,
                    seat=seat,
                    removed_units=removed,
                )
            else:
                checks["unlocks_continuity"]["passed"] += 1


def _verify_terminal_continuity(
    battle_id: str,
    rows: list[dict[str, Any]],
    violations: _IssueTracker,
    gaps: _IssueTracker,
    checks: dict[str, dict[str, int]],
    battle_stats: Counter[str],
) -> None:
    checks["terminal_continuity"]["checked"] += 1
    terminal_ok = True

    # Non-final rounds must not already have a player at <= 0 HP.
    for row in rows[:-1]:
        outcome_players = _outcome_by_player((row.get("snapshot") or {}).get("outcome"))
        dead_seats = [
            seat
            for seat, entry in outcome_players.items()
            if _is_finite_number(entry.get("reactor_hp_after"))
            and entry["reactor_hp_after"] <= 0
        ]
        if dead_seats:
            terminal_ok = False
            violations.add(
                "post_terminal_continuation",
                battle=battle_id,
                round=row["round"],
                dead_seats=sorted(dead_seats),
            )

    last_row = rows[-1]
    last_proj = last_row.get("projection")
    last_outcome = _outcome_by_player((last_row.get("snapshot") or {}).get("outcome"))
    dead_at_end = [
        seat
        for seat, entry in last_outcome.items()
        if _is_finite_number(entry.get("reactor_hp_after"))
        and entry["reactor_hp_after"] <= 0
    ]

    if dead_at_end:
        battle_stats["battles_complete_terminal"] += 1
    elif last_proj == "concession":
        battle_stats["battles_concession"] += 1
    elif last_proj == "incomplete":
        terminal_ok = False
        battle_stats["battles_incomplete"] += 1
        gaps.add(
            "incomplete_terminal_battle",
            battle=battle_id,
            last_round=last_row["round"],
            projection=last_proj,
        )
    else:
        battle_stats["battles_non_terminal_end"] += 1
        terminal_ok = False
        gaps.add(
            "non_terminal_battle_end",
            battle=battle_id,
            last_round=last_row["round"],
            projection=last_proj,
        )

    if terminal_ok:
        checks["terminal_continuity"]["passed"] += 1
    else:
        checks["terminal_continuity"]["failed"] += 1


def _build_promotion_blockers(
    unknowns: _IssueTracker,
    violations: _IssueTracker,
    gaps: _IssueTracker,
    checks: dict[str, dict[str, int]],
    target_rows: int,
) -> list[dict[str, Any]]:
    blockers: list[dict[str, Any]] = []

    if target_rows == 0:
        blockers.append(
            {
                "code": "no_target_build_rows",
                "severity": "blocker",
                "message": f"No rows found for target build {TARGET_BUILD}.",
                "count": 0,
            }
        )

    for code in sorted(unknowns.counts):
        blockers.append(
            {
                "code": code,
                "severity": "blocker",
                "message": f"Rejected unknown value category '{code}'.",
                "count": unknowns.counts[code],
            }
        )

    for code in sorted(violations.counts):
        blockers.append(
            {
                "code": code,
                "severity": "blocker",
                "message": f"Hard transition invariant violation '{code}'.",
                "count": violations.counts[code],
            }
        )

    for code in sorted(gaps.counts):
        blockers.append(
            {
                "code": code,
                "severity": "blocker",
                "message": f"Unverified transition gap '{code}'.",
                "count": gaps.counts[code],
            }
        )

    for name, bucket in sorted(checks.items()):
        if bucket["checked"] > 0 and bucket["unobservable"] > 0:
            code = f"{name}_unobservable"
            if not any(b["code"] == code for b in blockers):
                blockers.append(
                    {
                        "code": code,
                        "severity": "blocker",
                        "message": (
                            f"Check '{name}' has {bucket['unobservable']}/{bucket['checked']} "
                            "unobservable transitions."
                        ),
                        "count": bucket["unobservable"],
                    }
                )

    return blockers


def run(input_path: pathlib.Path) -> dict[str, Any]:
    """Run strict offline multi-round transition verification on a corpus archive.

    Only rows matching build 2386 are verified; rows from other builds are
    counted as skipped. Returns a JSON-serializable report dict with coverage,
    unknowns, violations, gaps, and promotion blockers.
    """
    path = pathlib.Path(input_path)
    unknowns = _IssueTracker()
    violations = _IssueTracker()
    gaps = _IssueTracker()

    checks: dict[str, dict[str, int]] = {
        "paired_actions": _make_check_bucket(),
        "hp_continuity": _make_check_bucket(),
        "supply_income_carry": _make_check_bucket(),
        "xp_and_level_continuity": _make_check_bucket(),
        "unlocks_continuity": _make_check_bucket(),
        "terminal_continuity": _make_check_bucket(),
    }

    total_rows = 0
    target_rows = 0
    non_target_build_rows = 0
    rounds_by_projection: Counter[str] = Counter()
    battles: dict[str, list[dict[str, Any]]] = defaultdict(list)

    with _open_jsonl(path) as handle:
        for line_no, raw_line in enumerate(handle, start=1):
            line = raw_line.strip()
            if not line:
                continue
            total_rows += 1
            try:
                row = json.loads(line)
            except json.JSONDecodeError as exc:
                violations.add("invalid_json_line", line=line_no, error=str(exc))
                continue

            if not isinstance(row, dict):
                violations.add("non_object_json_line", line=line_no)
                continue

            if str(row.get("build")) != TARGET_BUILD:
                non_target_build_rows += 1
                continue

            target_rows += 1
            schema = row.get("schema")
            if schema != SUPPORTED_SCHEMA:
                unknowns.add("unknown_schema", line=line_no, schema=schema)
                continue

            mode = row.get("mode")
            if mode != SUPPORTED_MODE:
                unknowns.add("unknown_mode", line=line_no, mode=mode)
                continue

            battle_id = row.get("battle")
            round_num = row.get("round")
            if not isinstance(battle_id, str) or not battle_id:
                violations.add("missing_battle_id", line=line_no)
                continue
            if not isinstance(round_num, int) or isinstance(round_num, bool) or round_num < 1:
                violations.add(
                    "invalid_round_number",
                    line=line_no,
                    round=round_num,
                )
                continue

            proj = row.get("projection")
            rounds_by_projection[str(proj)] += 1
            battles[battle_id].append(row)

    battle_stats: Counter[str] = Counter()
    transitions_total = 0
    transitions_checked = 0

    for index, key in enumerate(sorted(battles)):
        battle_id = str(index)
        raw_rows = battles[key]
        seen_rounds: set[int] = set()
        deduped_rows: list[dict[str, Any]] = []
        for row in raw_rows:
            rnum = row["round"]
            if rnum in seen_rounds:
                violations.add("duplicate_battle_round", battle=battle_id, round=rnum)
                continue
            seen_rounds.add(rnum)
            deduped_rows.append(row)

        deduped_rows.sort(key=lambda item: item["round"])
        if not deduped_rows:
            continue

        if deduped_rows[0]["round"] != 1:
            gaps.add(
                "battle_missing_round_1",
                battle=battle_id,
                first_round=deduped_rows[0]["round"],
            )

        for row in deduped_rows:
            _verify_round_row(
                row=row,
                battle_id=battle_id,
                round_num=row["round"],
                unknowns=unknowns,
                violations=violations,
                gaps=gaps,
                checks=checks,
            )

        for prev_row, next_row in zip(deduped_rows, deduped_rows[1:]):
            transitions_total += 1
            if next_row["round"] != prev_row["round"] + 1:
                gaps.add(
                    "missing_round_gap",
                    battle=battle_id,
                    from_round=prev_row["round"],
                    to_round=next_row["round"],
                )
                continue
            transitions_checked += 1
            _verify_transition(
                battle_id=battle_id,
                prev_row=prev_row,
                next_row=next_row,
                violations=violations,
                gaps=gaps,
                checks=checks,
            )

        _verify_terminal_continuity(
            battle_id=battle_id,
            rows=deduped_rows,
            violations=violations,
            gaps=gaps,
            checks=checks,
            battle_stats=battle_stats,
        )

    promotion_blockers = _build_promotion_blockers(
        unknowns=unknowns,
        violations=violations,
        gaps=gaps,
        checks=checks,
        target_rows=target_rows,
    )

    return {
        "schema_version": 1,
        "target_build": TARGET_BUILD,
        "summary": {
            "total_rows_read": total_rows,
            "target_build_rows": target_rows,
            "non_target_build_rows": non_target_build_rows,
            "battles": len(battles),
            "transitions_total": transitions_total,
            "transitions_checked": transitions_checked,
            "unknowns_count": unknowns.total(),
            "violations_count": violations.total(),
            "gaps_count": gaps.total(),
            "promotion_blockers_count": len(promotion_blockers),
            "passed": len(promotion_blockers) == 0,
        },
        "coverage": {
            "battles_total": len(battles),
            "battles_complete_terminal": battle_stats["battles_complete_terminal"],
            "battles_concession": battle_stats["battles_concession"],
            "battles_incomplete": battle_stats["battles_incomplete"],
            "battles_non_terminal_end": battle_stats["battles_non_terminal_end"],
            "rounds_total": target_rows,
            "rounds_by_projection": dict(sorted(rounds_by_projection.items())),
            "transitions_total": transitions_total,
            "transitions_checked": transitions_checked,
            "checks": checks,
        },
        "unknowns": unknowns.to_list(),
        "violations": violations.to_list(),
        "gaps": gaps.to_list(),
        "promotion_blockers": promotion_blockers,
    }
