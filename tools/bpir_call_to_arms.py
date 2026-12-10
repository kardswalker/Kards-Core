"""Build the reviewed Call to Arms rules from a local client export."""

import argparse
from pathlib import Path
import re
import subprocess

from bpir_training_base import all_units, board, buff, CREATED, create, create_seen_in_hand, definition, deploy, draw, matching, on, references, stat, subject
from bpir_training_batch import read_json, signature, write_json
from bpir_training_pack import CHOSEN, SOURCE, SUBJECT, condition, effect, equals, number, query, target, trigger, when

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def recipes():
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    units = board(unrevealed_covert=False)
    friends = all_units("friendly", unrevealed_covert=False)
    enemy_units = all_units("enemy", unrevealed_covert=False)
    enemies = target("all", query("enemy", "board", unrevealed_covert=False))
    hit = lambda to, amount: effect("damage", target=to, amount=amount)
    destroy = lambda to: effect("destroy", target=to)
    pin = lambda to: effect("pin", target=to)
    ge = lambda value, minimum: condition("less_or_equal", left=minimum, right=value)
    def any_of(*tests):
        return condition("not", condition=condition("and", conditions=[
            condition("not", condition=test) for test in tests
        ]))

    hq_defense = number("defense", target=own_hq)
    hq_low = condition("less_or_equal", left=hq_defense, right=10)
    hq_ahead = ge(hq_defense, number("add", left=number("defense", target=enemy_hq), right=1))
    next_to = lambda hq: number("add", left=number("position", target=hq), right=1)
    has = lambda q: condition("exists", target=target("first", q))
    has_fighter = has(board("friendly", kind="fighter", unrevealed_covert=False))
    has_bomber = has(board("friendly", kind="bomber", unrevealed_covert=False))
    kredits = lambda amount: effect("kredits", side="friendly", amount=amount)
    spend = lambda amount, *steps, otherwise=(): when(
        ge(number("kredits", side="friendly"), amount), kredits(-amount), *steps, otherwise=otherwise
    )
    advance = lambda *steps: on("move_to_frontline", *steps)
    def muster(card, zone="support", **options):
        return create(card, zone, muster=True, **options)

    mobilize = lambda: effect("grant_mobilize", target=CREATED)
    end = lambda *steps: on("end_turn", *steps, active_in="board", turn_side="friendly")

    # These packages have no card-specific graph. Printed keywords still apply.
    for name in ("unit_panzer_token", "unit_neutral_battalion", "unit_neutral_guard",
                 "unit_neutral_force", "location_crete_neutral", "location_reykjavik_neutral"):
        yield "card_" + name, {}

    played_at_edge = lambda to, right: equals(number("played_hand_edge", target=to, right=right), 1)
    yield "card_event_whispering_death", deploy(muster("unit_beaufighter_mk_21_anz", give_blitz=True),
        when(condition("not", condition=played_at_edge(SOURCE, True)), effect("force_end_turn")))
    yield "card_unit_the_adelaide_rifles", on("other_played_from_hand",
        when(subject(query("friendly", "any")), when(any_of(played_at_edge(SUBJECT, False), played_at_edge(SUBJECT, True)), stat("defense", own_hq, 1))), active_in="board")
    yield "card_unit_beaufighter_mk_21_anz", deploy(when(has_fighter, *buff(SOURCE, 2, 2)))
    yield "card_event_defend_the_pass", deploy(pin(CHOSEN),
        muster("unit_neutral_guard", position=next_to(own_hq)), stat("defense", own_hq, 1), required=units)
    guard_or_neutral = query("any", "board", units_only=True, any_of=[
        board(guard_only=True), board(faction="Neutral"),
    ])
    yield "card_event_metaxas_line", deploy(when(
        matching(CHOSEN, board(faction="Neutral", guard_only=True)), *buff(CHOSEN, 4, 2),
        otherwise=buff(CHOSEN, 2, 1)), required=guard_or_neutral)
    yield "card_event_war_guarantees", deploy(muster("unit_neutral_guard", position=next_to(own_hq)),
        muster("unit_neutral_force"), muster("unit_neutral_battalion"))
    spitfires = board("friendly", tag="subtype.spitfire", unrevealed_covert=False)
    spitfire_count = number("count", query=spitfires)
    yield "card_event_y_service", deploy(hit(enemies, number("add", left=2, right=spitfire_count)))
    yield "card_unit_essex_regiment", on("other_gained_defense",
        when(subject(query("friendly", "board", kind="hq")),
            effect("for_targets", target=target("all", spitfires), effects=[
                *buff({"kind": "bound"}, 1, 1),
                effect("operation_cost", target={"kind": "bound"}, amount=-1),
            ])), active_in="board")
    yield "card_unit_seafire_xv", end(stat("defense", own_hq, spitfire_count),
        *buff(target("all", spitfires), 1, 1))
    yield "card_unit_t17e1_staghound", on("damage", stat("defense", own_hq, number("event_amount")),
        active_in="board")
    yield "card_unit_infantry_regiment_23", on("after_attack", when(
        condition("less_or_equal", left=number("add", left=number("attack", target=SOURCE), right=1),
                  right=number("attack", target=SUBJECT)), kredits(3)), active_in="board")
    yield "card_event_defense_council", deploy(muster("unit_neutral_force"), mobilize(),
        muster("unit_neutral_force"), mobilize())
    yield "card_unit_m24_chaffee", deploy(when(condition("frontline_owned"), muster("unit_m24_chaffee")))
    yield "card_unit_115_panzergrenadier", deploy(muster("unit_panzer_token"))
    yield "card_unit_159_infantry_regiment", on("other_death",
        when(subject(board(area="any", faction="Neutral")), *buff(SOURCE, 2, 1)), active_in="board")
    yield "card_unit_croatian_legion", advance(hit(target("all", query("enemy", "support", unrevealed_covert=False)), 1))
    yield "card_unit_oldenburg_regiment", dict(effects=[
        trigger("move_to_frontline", draw()),
        trigger("deploy", effect("create", card="card_unit_neutral_guard", side="enemy",
                                 zone="support", muster=True, position=next_to(enemy_hq))),
    ])
    yield "card_unit_tatra_division", advance(effect("return_to_hand", target=SOURCE),
        muster("unit_panzer_token", "front"), muster("unit_panzer_token", "front"))
    yield "card_unit_l3_35", deploy(when(hq_ahead, *buff(SOURCE, 1, 1)))
    yield "card_event_abcd_encirclement", deploy(draw(),
        when(ge(hq_defense, 11), hit(own_hq, 3)))
    yield "card_event_final_attack", deploy(muster("unit_ki_51_sonia", give_blitz=True),
        muster("unit_a5m4_claude", give_blitz=True))
    yield "card_event_road_to_rangoon", deploy(when(hq_low,
        *buff(all_units("friendly", faction="Japan"), 3, 3),
        otherwise=buff(all_units("friendly", faction="Japan"), 1, 1)))
    yield "card_unit_154th_regiment", deploy(effect("select_card",
        pool=["card_unit_ki_51_sonia", "card_unit_a5m4_claude", "card_event_air_superiority"],
        effects=[effect("create_selected", side="friendly", zone="hand")]))
    yield "card_unit_28th_infantry_detachment", deploy(when(hq_low, *buff(SOURCE, 3, 3)))
    yield "card_unit_giretsu", deploy(when(condition("exists", target=CHOSEN),
        effect("memory", target=SOURCE, key="giretsu_attack", value=number("attack", target=CHOSEN)),
        destroy(CHOSEN), hit(own_hq, number("memory", target=SOURCE, key="giretsu_attack")),
    ), required=board("enemy"), optional=True)
    yield "card_unit_okayama_regiment_inv", deploy(when(has_fighter,
        when(has_bomber, *buff(SOURCE, 3, 3), otherwise=buff(SOURCE, 1, 1)),
        otherwise=[when(has_bomber, *buff(SOURCE, 1, 1))]))
    yield "card_unit_7th_infantry_regiment", dict(effects=[
        trigger("move_to_frontline", hit(own_hq, 1)),
        trigger("other_move_to_frontline", when(subject(board("friendly", "front")), hit(own_hq, 1),
            otherwise=[when(subject(board("enemy", "front")), hit(enemy_hq, 1))]), active_in="board"),
    ])
    yield "card_event_line_of_fire_inv", deploy(when(equals(number("choose_one"), 0),
        muster("unit_su_76"), hit(own_hq, 4), otherwise=create_seen_in_hand("unit_su_76") * 2),
        choose_one_count=2)
    yield "card_event_raging_battle", deploy(destroy(all_units(damaged_only=True, unrevealed_covert=False)))
    yield "card_unit_163rd_rifles", deploy(muster("unit_t_70", position=next_to(own_hq)))
    yield "card_unit_211th_basargino_inv", on("other_enter_play", when(
        condition("and", conditions=[subject(board("friendly")), equals(number("event_method"), 6)]),
        stat("attack", SUBJECT, 1), effect("grant_shock", target=SUBJECT)), active_in="board")
    yield "card_unit_ob_2_armored_train", dict(**end(effect("grant_mobilize", target=SOURCE)),
        combat={"cannot_attack": True})
    yield "card_unit_panfilov_division", end(hit(own_hq, 1))
    yield "card_unit_tuvan_people_army", on("other_enter_play", when(
        condition("and", conditions=[subject(board("friendly", card="card_unit_light_infantry")),
                                    any_of(*(equals(number("event_method"), n) for n in (1, 6)))]),
        *buff(SUBJECT, 1, 2), hit(own_hq, 1)), active_in="board")
    adjacent_units = all_units(adjacent_to=CHOSEN, unrevealed_covert=False)
    alamo_targets = {"kind": "list", "targets": [CHOSEN, adjacent_units]}
    yield "card_event_alamo_scouts", deploy(spend(4, hit(alamo_targets, 3),
        otherwise=[hit(alamo_targets, 1)]), required=units)
    yield "card_event_aztec_eagles", deploy(spend(3, destroy(all_units(min_defense_expr=4,
        unrevealed_covert=False)), otherwise=[destroy(CHOSEN)]), required=board(min_defense_expr=4))
    yield "card_event_flying_tigers_inv", deploy(when(has_bomber, muster("unit_p40_warhawk"), mobilize()),
        muster("unit_p40_warhawk"), mobilize())
    yield "card_event_napalm_inv", deploy(spend(8, hit(enemies, 12), otherwise=[hit(enemy_units, 4)]))
    yield "card_unit_16th_infantry_regiment", advance(spend(1, *buff(friends, 1, 1)))
    yield "card_unit_merril_marauder", deploy(spend(4, *buff(SOURCE, 4, 4)))
    yield "card_unit_rock_of_the_marne", advance(spend(6, hit(enemies, 3)))
    yield "card_unit_the_lost_battalion", dict(effects=[
        trigger("move_to_frontline", effect("draw_cards", target=target("first", board("friendly", "deck", deck_order=True)))),
        trigger("other_move_to_frontline", when(subject(board("friendly", "front")),
            effect("draw_cards", target=target("first", board("friendly", "deck", deck_order=True)))), active_in="board"),
    ])
    yield "card_unit_thunderbird_inv", deploy(spend(4, *create_seen_in_hand("unit_thunderbird_inv")))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bpir", type=Path)
    parser.add_argument("assets", type=Path)
    parser.add_argument("catalog", type=Path)
    parser.add_argument("codes", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--baseline", type=Path, help="Previous client catalog for identifying new tokens and locations")
    parser.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    cards = {card["id"]: card for card in read_json(args.catalog)}
    codes = {entry["card"]: entry["deck_code_id"] for entry in read_json(args.codes)}
    assets = {path.stem: path for path in args.assets.rglob("card_*.uasset")}
    reviewed = read_json(HERE / "bpir_call_to_arms_hashes.json")
    old_packs = (path for path in (ROOT / "engine/data").glob("*.json") if path != args.output.resolve())
    known = {card["id"] for path in old_packs if isinstance(pack := read_json(path), dict)
             for card in pack.get("cards", []) if not {"stub", "unsupported"}.intersection(card.get("tags", []))}
    specs = dict(recipes())
    assert specs.keys() == reviewed.keys(), "Mismatched recipe and fingerprint inventory"
    definitions, report = {}, {}
    for name in sorted(reviewed):
        path = assets[name]
        cpp = subprocess.run([args.bpir, "cpp", path], check=True, capture_output=True, encoding="utf-8").stdout
        if signature(cpp, name, ())[0] != reviewed[name]:
            raise ValueError(f"Blueprint graph changed for {name}")
        check = subprocess.run([args.bpir, "check", path], check=True, capture_output=True, encoding="utf-8")
        if not re.search(r"checked \d+ functions: 0 errors, 0 warnings", check.stdout):
            raise ValueError(f"Blueprint verification failed for {name}: {check.stdout}")
        card = cards[name]
        if card["type"] == "location":
            card = card | {"type": "hq"}
        spec = specs[name]
        if card["flags"].get("hasMobilize"):
            spec = spec | {"combat": spec.get("combat", {}) | {"mobilize": True}}
        code = codes.get(name)
        definitions[name] = definition(card, code or None, spec)
        report[name] = "imported"
    for name, card in definitions.items():
        missing = set(references(card)) - known - definitions.keys()
        if missing:
            raise ValueError(f"{name}: missing definitions {sorted(missing)}")
    baseline = {card["id"] for card in read_json(args.baseline)} if args.baseline else cards.keys()
    for name, card in sorted(cards.items()):
        if (card["cardSet"] == "CallToArms" or name not in baseline) and name not in report:
            report[name] = "needs blueprint rule"
    write_json(args.output, {"id": "training-call-to-arms", "version": 1, "cards": list(definitions.values())})
    write_json(args.report, report)
    print(f"Imported {len(definitions)} reviewed definitions.")


if __name__ == "__main__":
    main()
