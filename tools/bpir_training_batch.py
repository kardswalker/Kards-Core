"""Batch-lower recognized BPIR2Cpp card graphs into a Headless training pack."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess

from bpir_training_pack import ROOT, effect, query, trigger

RULES_PATH = Path(__file__).with_name("bpir_training_batch_rules.json")
PACKS = ("pack-full", "training-blueprints")
KEYWORDS = {
    "hasAmbush": "ambush", "hasFury": "fury", "hasGuard": "guard",
    "hasSmokescreen": "smokescreen", "hasSalvage": "salvage",
}
FLAGS = {*KEYWORDS, "hasBlitz", "hasDeployment", "hasDestruction"}
KINDS = {"infantry", "tank", "artillery", "bomber", "fighter", "order"}
CHOSEN = {"kind": "chosen"}

# Extract only arguments whose positions have been reviewed. Everything else,
# including labels, branches, output arguments and callbacks, stays in the hash.
PARAMETERS = {
    "draw": r'"DrawCardsFromDeckBySide", \{IV\("cardID"\), IV\("side"\), (\d+),',
    "spawn": r'"SpawnCardInHandBySide", \{IV\("side"\), Name\("(card_\w+)"\),',
    "damage": r'Set\(v_damage, (\d+)\);',
    "attack": r'"ChangeAttack", \{IV\("tempCard"\), IV\("cardID"\), (\d+),',
    "defense": r'"ChangeDefense", \{IV\("tempCard"\), IV\("cardID"\), (\d+),',
    "self_attack": r'"ChangeAttack", \{self, IV\("cardID"\), (\d+),',
    "self_defense": r'"ChangeDefense", \{self, IV\("cardID"\), (\d+),',
    "max_cost": r'\{v_CallFunc_getAndDecryptKredit_decryptedKredit, (\d+)\}\)\);',
}
PROFILES = (
    ("draw",), ("spawn",), ("damage",), ("attack", "defense"),
    ("self_attack", "self_defense"), ("max_cost",), (),
)


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))


def signature(cpp, card_id, parameters):
    values = {}
    for name in parameters:
        hits = list(re.finditer(PARAMETERS[name], cpp))
        if len(hits) != 1:
            return None
        start, end = hits[0].span(1)
        value = cpp[start:end]
        values[name] = int(value) if value.isdecimal() else value
        cpp = cpp[:start] + f"${name}" + cpp[end:]
    # Only the generated graph symbol names vary across cards of the same shape.
    lines = (line.strip() for line in cpp.replace(f"ExecuteUbergraph_{card_id}",
                                                  "ExecuteUbergraph_CARD").splitlines())
    normalized = "\n".join(line for line in lines if line and not line.startswith("//"))
    return sha256(normalized.encode()).hexdigest(), values


def lower(cpp, card, rules):
    for profile in PROFILES:
        match = signature(cpp, card["id"], profile)
        if match and match[0] in rules:
            rule, values = rules[match[0]], match[1]
            break
    else:
        return "unrecognized graph", None
    # Keep static data with rule behavior out until there is a corresponding
    # Headless binding. Presentation-only card text is never used as a recipe.
    raw = card["raw"]
    if (card["usedTriggers"] != rule.get("registered_triggers", [])
            or card["chooseOneCards"] or set(card["flags"]) - FLAGS
            or raw.get("receivedAbilitiesFromCards")
            or any(value for key, value in raw.items()
                   if key.lower().startswith(("custom", "heavyarmor", "can", "cipher"))
                   or key.startswith("select") and key != "selectTargetOnPlayedFromHand")):
        return "unsupported static behavior", None
    targeting = rule.get("targeting")
    if bool(raw.get("selectTargetOnPlayedFromHand")) != bool(targeting):
        return "targeting metadata disagrees with graph", None
    op = rule["operation"]
    if op == "draw":
        bindings = [effect("draw", side="friendly", count=values["draw"])]
    elif op == "spawn":
        bindings = [effect("create", card=values["spawn"], side="friendly", zone="hand")
                    for _ in range(rule.get("count", 1))]
    elif op == "buff":
        bindings = [effect("native_stat", target=CHOSEN, stat=stat, amount=values[stat])
                    for stat in ("attack", "defense")]
    elif op == "buff_self":
        bindings = [effect("native_stat", target={"kind": "source"}, stat=stat, amount=values[f"self_{stat}"])
                    for stat in ("attack", "defense")]
    elif op == "damage":
        bindings = [effect("damage", target=CHOSEN, amount=values["damage"])]
    elif op == "retreat":
        bindings = [effect("retreat", target=rule.get("affected", CHOSEN))]
    else:
        assert op == "destroy"
        bindings = [effect("destroy", target=CHOSEN)]
    extra = {}
    if targeting:
        extra["targeting"] = query("any", "board", units_only=True) | targeting
        if "max_cost" in values:
            extra["targeting"]["max_cost"] = values["max_cost"]
        if card["type"] != "order":
            extra["targeting_optional"] = True
    if "condition" in rule:
        bindings = [effect("if", condition=rule["condition"], then=bindings)]
    options = {"active_in": rule["active_in"]} if "active_in" in rule else {}
    return "converted", (trigger(rule["trigger"], *bindings, **options), extra)


def make_definition(card, code, binding, extra):
    raw = card["raw"]
    tags = card["gameplayTags"] + ["rarity." + card["rarity"]]
    if raw.get("isReserved"):
        tags.append("reserved")
    if card["cardSet"] == "OnlySpawnable":
        tags.append("only_spawnable")
    combat = {out: True for flag, out in KEYWORDS.items() if card["flags"].get(flag)}
    return dict(id=card["id"], title=card["name"], kind=card["type"],
                faction=card["faction"], native_code=code, tags=tags,
                attack=raw.get("attack", 0), defense=raw.get("defense", 0),
                operation_cost=raw.get("operationCost", 0), cost=raw.get("kredits", 0),
                blitz=card["flags"].get("hasBlitz", False), effects=[binding],
                **({"combat": combat} if combat else {}), **extra)


def convert(bpir, asset, card, code, rules):
    if asset is None:
        return {"status": "missing asset"}, None
    cpp = subprocess.run([bpir, "cpp", asset], capture_output=True, encoding="utf-8")
    if cpp.returncode:
        return {"status": "BPIR2Cpp export failed"}, None
    status, result = lower(cpp.stdout, card, rules)
    if result is None:
        callbacks = re.findall(r"^BpVar v_(?!ExecuteUbergraph_)(\w+)\(", cpp.stdout, re.MULTILINE)
        return {"status": status, "functions": callbacks}, None
    check = subprocess.run([bpir, "check", asset], capture_output=True, encoding="utf-8")
    if check.returncode or not re.search(r"checked \d+ functions: 0 errors, 0 warnings", check.stdout):
        return {"status": "BPIR2Cpp check failed"}, None
    return {"status": "converted"}, make_definition(card, code, *result)


def write_json(path, value):
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def created_cards(effects):
    for step in effects:
        if step["op"] == "create":
            yield step["card"]
        elif step["op"] == "if":
            yield from created_cards(step["then"])
            yield from created_cards(step.get("otherwise", []))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bpir", type=Path)
    parser.add_argument("assets", type=Path, help="directory containing extracted cooked card packages")
    parser.add_argument("output", type=Path)
    parser.add_argument("--report", type=Path, required=True)
    parser.add_argument("--workers", type=int, default=6)
    args = parser.parse_args()
    rules = read_json(RULES_PATH)
    assets = {}
    for path in args.assets.rglob("card_*.uasset"):
        if path.stem in assets:
            parser.error(f"Duplicate card package: {path} and {assets[path.stem]}")
        assets[path.stem] = path
    if not assets:
        parser.error(f"No cooked card packages in {args.assets}")

    codes = {entry["card"]: entry["deck_code_id"] for entry in
             read_json(ROOT / "local-data/deckCodeIDsTable2.json") if entry["deck_code_id"]}
    catalog = read_json(ROOT / "local-data/training_cards.json")
    existing = {}
    for pack in PACKS:
        existing.update((card["id"], card)
                        for card in read_json(ROOT / f"engine/data/{pack}.json")["cards"])
    known = {name for name, card in existing.items()
             if not {"stub", "unsupported"}.intersection(card.get("tags") or [])}
    candidates = [card for card in sorted(catalog, key=lambda card: card["id"])
                  if card["id"] not in known and card["id"] in codes
                  and card["type"] in KINDS and card["faction"] and card["rarity"]]

    def run(card):
        return convert(args.bpir, assets.get(card["id"]), card, codes[card["id"]], rules)

    report, definitions = {}, {}
    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        for card, (status, definition) in zip(candidates, pool.map(run, candidates), strict=True):
            report[card["id"]] = status
            if definition:
                definitions[card["id"]] = definition

    # Prune transitively so a card cannot generate an unavailable definition.
    while True:
        available = known | definitions.keys()
        blocked = {name: {ref for binding in card["effects"]
                          for ref in created_cards(binding["effects"]) if ref not in available}
                   for name, card in definitions.items()}
        missing = {name: refs for name, refs in blocked.items() if refs}
        if not missing:
            break
        for name, refs in missing.items():
            report[name] = {"status": "missing generated card", "cards": sorted(refs)}
            del definitions[name]

    write_json(args.report, report)
    if not definitions:
        parser.error(f"No supported cards converted. See {args.report}")
    write_json(args.output, dict(id="training-blueprints-batch", version=1,
                                 cards=list(definitions.values())))
    print(f"Imported {len(definitions)} of {len(candidates)} candidates. See {args.report}")


if __name__ == "__main__":
    main()
