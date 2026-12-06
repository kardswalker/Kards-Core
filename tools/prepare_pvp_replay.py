import argparse
import collections
import json
import lzma
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("source", type=Path)
parser.add_argument("output", type=Path)
parser.add_argument("--exclude-match", type=int, action="append", default=[])
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True)
excluded = set(args.exclude_match)
modes, kinds, formats, results, starts = (collections.Counter() for _ in range(5))
with lzma.open(args.source, "rt", encoding="utf-8") as source, (args.output / "input.jsonl").open("w", encoding="utf-8") as out:
    for line in source:
        entry = json.loads(line)
        match = entry["match"]
        if match["match_id"] in excluded:
            continue
        mode = match["match_type"]
        if mode not in ("classic", "unranked", "draft", "unlocking"):
            continue
        modes[mode] += 1
        actions = []
        for wrapper in entry["actions"]:
            action = wrapper["action"]
            formats[type(action).__name__] += 1
            if not isinstance(action, dict):
                actions.append({"action_id": wrapper["action_id"], "action_type": "ExportActionUndecoded"})
                continue
            kept = {key: action.get(key) for key in ("action_id", "action_type", "turn_number", "action_data")}
            if isinstance(kept["action_data"], dict):
                kept["action_data"] = {key: value for key, value in kept["action_data"].items()
                                       if key not in ("winner_id", "loser_id")}
            actor = action.get("player_id")
            kept["player_id"] = 1 if actor == match["player_left"] else 2 if actor == match["player_right"] else None
            actions.append(kept)
            kinds[kept["action_type"]] += 1
        reason = match.get("finish_reason")
        results[str(reason)] += 1
        starts[(actions[0]["action_type"], str((actions[0].get("action_data") or {}).get("side"))) if actions else ("empty", "")] += 1
        sides = []
        for side in ("left", "right"):
            def field(name):
                return match.get(f"{side}_{name}")
            deck_data = field("deck_data") or {}
            cards = field("cards_data")
            # Only the HQ carries faction in this export. The replay adapter does
            # not read faction on non-HQ cards.
            for card in (cards or [])[1:]:
                card.setdefault("faction", "")
            sides.append({
                "cards": cards,
                "hand": field("hand_cards"),
                "deck": field("deck_cards") if side == "left" else match.get("right_deck_cars", match.get("right_deck_cards")),
                "replacements": field("replacement_cards"),
                "discarded": field("discarded_card"),
                "mulligan_ops": field("mulligan_ops"),
                "ally": deck_data.get("ally_country"),
            })
        row = {
            "id": match["match_id"], "mode": mode, "sides": sides, "actions": actions, "action_ids": match["actions"],
            "winner": match.get("winner_side"), "reason": reason,
        }
        out.write(json.dumps(row, separators=(",", ":")) + "\n")
report = {"modes": modes, "kinds": kinds, "formats": formats, "finish_reasons": results,
          "opening_actions": {str(key): value for key, value in starts.items()}}
(args.output / "source-summary.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
print(json.dumps(report, indent=2))
