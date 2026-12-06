import argparse
import collections
import json
import re
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("--baseline", type=Path, help="results.jsonl from an earlier run of the same corpus")
args = parser.parse_args()
counts = collections.Counter()
statuses = collections.defaultdict(collections.Counter)
open_errors = collections.Counter()
misses = collections.Counter()
failures = collections.Counter()
first_failure_turns = collections.Counter()
replay_failure_cards = collections.Counter()
checksum_patterns = collections.Counter()
bots = collections.defaultdict(collections.Counter)
bot_actions = collections.Counter()
bot_errors = collections.Counter()
skipped_cards = collections.Counter()
examples = collections.defaultdict(list)
baseline = {}
transitions = collections.defaultdict(collections.Counter)
bot_transitions = collections.defaultdict(collections.Counter)
past_baseline_failure = collections.Counter()
if args.baseline:
    with args.baseline.open(encoding="utf-8") as original_results:
        for line in original_results:
            row = json.loads(line)
            baseline[row["id"]] = row

def remember(group, entry):
    if len(examples[group]) < 4:
        examples[group].append(entry)

def error_category(message):
    return re.sub(r"\b\d+\b", "#", message)

def takeover_status(trial):
    if trial["error"]:
        return "failed"
    if trial["actions"] == {"XActionEndOfTurn": 1}:
        return "end_only_with_legal_options" if trial["alternatives_at_end"] else "end_only_without_legal_options"
    return "played"

with (args.directory / "results.jsonl").open(encoding="utf-8") as source, \
        (args.directory / "input.jsonl").open(encoding="utf-8") as original:
    for line, tape in zip(source, original):
        row = json.loads(line)
        capture = json.loads(tape)
        if row["id"] != capture["id"]:
            raise ValueError("result order differs from input")
        status = row["status"]
        old = baseline.get(row["id"])
        if old:
            transitions[old["status"]][status] += 1
            old_trials = {trial["after_action_id"]: trial for trial in old.get("takeovers", [])}
            for trial in row.get("takeovers", []):
                previous = old_trials.get(trial["after_action_id"])
                if previous:
                    bot_transitions[takeover_status(previous)][takeover_status(trial)] += 1
            old_failure = old.get("first_failure")
            if old["status"] == "replay_mismatch" and old_failure and old_failure.get("action_index") is not None \
                    and row.get("accepted_actions", 0) > old_failure["action_index"]:
                old_data = (old_failure.get("action") or {}).get("action_data") or {}
                key = old_failure["error"]
                card = old_data.get("attacker_card_name") or old_data.get("card_name")
                past_baseline_failure[(error_category(key), card)] += 1
            if old["status"] == "complete_pass" and status != "complete_pass":
                remember("baseline: previously complete", {"match": row["id"], "status": status,
                         "action": (row.get("first_failure") or {}).get("action_id")})
        counts["matches"] += 1
        counts["snapshot_verified"] += bool(row.get("opening_snapshot_valid"))
        counts["first_turn_verified"] += bool(row.get("opening_engine_valid"))
        counts["accepted_actions"] += row.get("accepted_actions", 0)
        counts["exported_actions"] += row["exported_actions"]
        statuses[row["mode"]][status] += 1
        misses.update(row.get("missing_cards", []))
        failure = row.get("first_failure")
        if failure:
            error = error_category(failure["error"])
            example = {"match": row["id"], "action": failure["action_id"], "turn": failure.get("logged_turn"),
                       "details": failure.get("description")}
            if status == "replay_mismatch":
                failures[error] += 1
                action = failure.get("action") or {}
                data = action.get("action_data") or {}
                card = data.get("card_name") or data.get("attacker_card_name") or data.get("cardNameToSpawn")
                if card:
                    replay_failure_cards[error, card] += 1
                if error == "HQ checksum diverged":
                    side = action.get("player_id")
                    expected = str(failure["expected_enemy_hq"])
                    own_hq = str(failure["actual_hq_by_side"].get(str(side - 1))) if side in (1, 2) else None
                    previous = (failure.get("previous_action") or {}).get("action_data") or {}
                    same_as_previous = expected == str(previous.get(f"{row['id'] % 100:02d}"))
                    checksum_patterns[(action.get("action_type"), expected == own_hq, same_as_previous)] += 1
                if failure.get("logged_turn") is not None:
                    first_failure_turns[failure["logged_turn"]] += 1
                remember("replay: " + error, example)
            elif status != "unsupported_opening_cards":
                open_errors[error] += 1
                remember("opening: " + error, example)

        group = bots["complete_capture" if status == "complete_pass" else "validated_prefix"]
        for trial in row.get("takeovers", []):
            group["tested"] += 1
            error = trial["error"]
            if error:
                group["failed"] += 1
                bot_errors[error_category(error.split("; turn=", 1)[0])] += 1
                remember("bot: " + error_category(error.split("; turn=", 1)[0]),
                         {"match": row["id"], "after_action": trial["after_action_id"],
                          "turn": trial["turn"], "side": trial["side"], "error": error})
                continue
            group["passed"] += 1
            actions = trial["actions"]
            bot_actions.update(actions)
            if actions == {"XActionEndOfTurn": 1}:
                group["end_only"] += 1
                alternatives = trial["alternatives_at_end"]
                if alternatives:
                    group["end_only_with_legal_options"] += 1
                    skipped_cards.update(set(option["card"] for option in alternatives if option["card"]))
                    # A valid human play of a listed alternative makes the pass easy to reproduce.
                    index = trial["after_action_id"]
                    if index < row["accepted_actions"]:
                        human = capture["actions"][index]
                        data = human.get("action_data") or {}
                        kind = {"XActionPlayCardFromHand": "deploy", "XActionMoveCardToLine": "move",
                                "XActionAttackCard": "attack"}.get(human["action_type"])
                        target = str(data.get("2" if kind == "deploy" else "1"))
                        if any(option["kind"] == kind and str(option["card_id"]) == str(data.get("0"))
                               and (kind == "move" or str(option["target"]) == target)
                               for option in alternatives):
                            group["end_only_human_played_same_legal_option"] += 1
                            remember("bot: human used skipped option",
                                     {"match": row["id"], "turn": trial["turn"], "action": human})
                    remember("bot: end turn with alternatives",
                             {"match": row["id"], "turn": trial["turn"], "options": alternatives})
            if trial["hand_full_at_end"]:
                group["full_hand_at_end"] += 1
                group["full_hand_with_legal_options"] += bool(trial["alternatives_at_end"])

def sorted_counts(counter):
    return dict(counter.most_common())

report = {
    "counts": counts, "status_by_mode": statuses, "opening_errors": sorted_counts(open_errors),
    "unsupported_opening_cards": sorted_counts(misses), "replay_failures": sorted_counts(failures),
    "replay_failure_cards": [{"error": error, "card": card, "matches": count}
                             for (error, card), count in replay_failure_cards.most_common()],
    "checksum_patterns": [{"action_type": kind, "equals_own_hq": own, "equals_previous": previous, "matches": count}
                          for (kind, own, previous), count in checksum_patterns.most_common()],
    "first_failure_turns": dict(sorted(first_failure_turns.items())), "takeovers": bots,
    "bot_actions": sorted_counts(bot_actions), "bot_errors": sorted_counts(bot_errors),
    "cards_passed_over_on_empty_turns": sorted_counts(skipped_cards), "examples": examples,
}
if args.baseline:
    report["baseline_comparison"] = {
        "status_transitions": transitions,
        "paired_takeover_transitions": bot_transitions,
        "now_accepted_past_previous_failure": [
            {"error": error, "card": card, "matches": count}
            for (error, card), count in past_baseline_failure.most_common()
        ],
    }
(args.directory / "summary.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
print(json.dumps({key: value for key, value in report.items() if key not in
                  ("examples", "unsupported_opening_cards", "cards_passed_over_on_empty_turns",
                   "replay_failure_cards", "checksum_patterns", "baseline_comparison")}, indent=2))
