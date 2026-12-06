"""Build reviewed Headless supplements from cooked card assets."""
import argparse
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess

from bpir_training_batch import KINDS, read_json, write_json
from bpir_training_pack import (
    CHOSEN, ROOT, SOURCE, SUBJECT, condition, effect, equals, memory, number, query,
    remember, target, trigger, when,
)

FACTIONS = ("Britain", "USA", "Germany", "Soviet", "Japan")
HASHES = Path(__file__).with_name("bpir_training_base_hashes.json")
DEPENDENCIES = {
    "card_unit_brewster_f2a": "USA/specialCards",
    "card_unit_5th_sasebo_snlf": "Japan/NavalWarfare/units",
    "card_unit_22nd_guards_brigade_vet": "Britain/specialCards",
}
KEYWORDS = {
    "hasAmbush": "ambush", "hasFury": "fury", "hasGuard": "guard",
    "hasSmokescreen": "smokescreen", "hasSalvage": "salvage", "hasShock": "shock",
}
FLAGS = {*KEYWORDS, "hasBlitz", "hasDeployment", "hasDestruction"}
BOUND = {"kind": "bound"}
CREATED = {"kind": "created"}
INSTIGATOR = {"kind": "instigator"}
GROUND = ["infantry", "tank", "artillery"]
AIR = ["fighter", "bomber"]
MOBILE = "CanMoveAndAttackInTheSameTurn"

# GetAllActiveStaticCards admits these sets in the regular training profile.
# The host enables Oceania Storm and serves an empty card blacklist.
ACTIVE_CARD_SETS = {
    "Basic", "Expansion2019", "Campaign2020", "Breakthrough", "Legions", "WorldAtWar",
    "BrothersInArms", "WinterWar", "CovertOps", "BloodAndIron", "NavalWarfare",
    "Homefront", "OceaniaStorm", "CurrentExpansion",
}

# Per-card ordering recovered from PvP replays. Start from the runtime
# registration order and leave the membership and other cards' pools intact.
REVIEWED_POOL_SWAPS = {
    "card_unit_ki_27_nate": (
        ("34th_infantry_regiment", "5th_sasebo_snlf"),
        ("ki_51_sonia", "shibata_regiment"),
    ),
    "card_unit_kokuras_sword": (
        ("kyoto_regiment", "3rd_mixed_regiment"),
        ("type_1_chi_he", "9th_guards_regiment"),
        ("33rd_recon", "51st_recon"),
        ("himeji_regiment", "type_88_aa_gun"),
    ),
    "card_event_experimental_flight": (
        ("c6n_saiun", "shiden"),
        ("pete", "dinah_iii"),
        ("c6n_saiun", "ki_83"),
        ("ki_30_ann", "c6n_saiun"),
    ),
}


def reviewed_random_pool(source, candidates):
    runtime_order = read_json(ROOT / "local-data/client_static_order_runtime.json")
    members = set(candidates)
    pool = [card for card in runtime_order if card in members]
    if len(pool) != len(candidates) or set(pool) != members:
        raise ValueError(f"Runtime registration order does not cover {source}")
    for first, second in REVIEWED_POOL_SWAPS[source]:
        left = pool.index("card_unit_" + first)
        right = pool.index("card_unit_" + second)
        pool[left], pool[right] = pool[right], pool[left]
    return pool


def static_pool(catalog, static_order, source, faction, kinds, max_cost):
    include_reserved = catalog[source]["raw"].get("isReserved", False)
    return [
        card_id for card_id in static_order
        if (card := catalog[card_id])["faction"] == faction
        and card["type"] in kinds
        and card["cardSet"] in ACTIVE_CARD_SETS
        and card["raw"].get("kredits", 0) <= max_cost
        and (include_reserved or not card["raw"].get("isReserved"))
    ]


def board(side="any", area="board", **filters):
    return query(side, area, units_only=True, **filters)


def all_units(side="any", area="board", **filters):
    return target("all", board(side, area, **filters))


def stat(stat_name, to, amount):
    return effect("native_stat", target=to, stat=stat_name, amount=amount)


def buff(to, attack, defense):
    return [stat("attack", to, attack), stat("defense", to, defense)]


def heal(to):
    return effect("heal", target=to, amount=100000)


def draw(count=1):
    return effect("draw", side="friendly", count=count)


def matching(to, q):
    return condition("matches", target=to, query=q)


def subject(q):
    return condition("subject_matches", query=q)


def create(card, zone="support", **extra):
    return effect("create", card="card_" + card, side="friendly", zone=zone, **extra)


def create_seen_in_hand(card):
    return [create(card, "hand"), effect("mark_hand_seen", target=CREATED)]


def fresh_copy(source, zone="hand", **extra):
    return effect("fresh_copy", side="friendly", zone=zone, **{"from": source}, **extra)


def aura(to, attack, **extra):
    return dict(auras=[dict(target=to, attack=attack, **extra)])


def deploy(*steps, required=None, optional=False, **extra):
    result = dict(effects=[trigger("deploy", *steps)], **extra)
    if required is not None:
        result["targeting"] = required
        if optional:
            result["targeting_optional"] = True
    return result


def on(event, *steps, **options):
    return dict(effects=[trigger(event, *steps, **options)])


def recipes(nate_candidates, atlantic_candidates, soviet_infantry):
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    enemy_hand = query("enemy", "hand")
    enemy_unit = board("enemy")
    friendly_units = all_units("friendly", unrevealed_covert=False)
    enemy_rand = target("random", board("enemy", unrevealed_covert=False))
    frontline_owned = condition("frontline_owned")
    damage = lambda to, amount: effect("damage", target=to, amount=amount)
    discard_enemy = effect("discard_random", side="enemy", count=1)
    destroy = lambda to: effect("destroy", target=to)
    send_to_hand = lambda to: effect("return_to_hand", target=to)
    pin = lambda to: effect("pin", target=to)
    new_slot = effect("extra_slot", side="friendly", gain=True)
    fire_counter = effect("trigger_countermeasure", target=SOURCE)
    armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
    counter = {"countermeasure": True}
    after_play_counter = {"countermeasure": True, "counter_after_play": True}
    begin = lambda key: remember(key, number("turn"))
    next_turn = lambda key, delay: condition("and", conditions=[
        condition("memory_exists", target=SOURCE, key=key),
        equals(number("add", left=memory(key), right=delay), number("turn")),
    ])
    adjacent_ground = all_units(adjacent_to=SOURCE, ground_only=True, unrevealed_covert=False)
    unit_beside = number("add", left=number("position", target=SOURCE), right=1)
    self_killed = equals(number("card_id", target=INSTIGATOR), number("card_id", target=SOURCE))
    source_on_board = matching(SOURCE, board("friendly"))
    def either(*conditions):
        return condition("not", condition=condition("and", conditions=[
            condition("not", condition=test) for test in conditions
        ]))

    # Britain
    yield "event_atlantic_convoy", deploy(*(effect("create_random", side="friendly",
        zone=zone, pool=atlantic_candidates) for zone in ("support", "hand")))
    yield "event_national_fire_service", dict(combat={
        "countermeasure": True, "headquarters_damage_counter": True
    })
    veteran_turns = "guards_turns_in_play"
    yield "unit_22nd_guards_brigade", dict(
        veteran_upgrade="card_unit_22nd_guards_brigade_vet",
        effects=[
            trigger("enter_play", when(condition("not", condition=condition(
                "memory_exists", target=SOURCE, key=veteran_turns)), remember(veteran_turns, 1))),
            trigger("start_turn", when(equals(number("is_veteran", target=SOURCE), 0),
                when(equals(memory(veteran_turns), 3), effect("make_veteran", target=SOURCE),
                     otherwise=[remember(veteran_turns, number("add", left=memory(veteran_turns), right=1))])),
                turn_side="friendly", active_in="board"),
            trigger("reset", remember(veteran_turns, None)),
            trigger("becoming_veteran", damage(target("all", query("enemy", "board", unrevealed_covert=False)), 3)),
        ],
    )
    yield "unit_22nd_guards_brigade_vet", {}
    yield "unit_gladiator_escort", dict(combat={"escorts_definition": "card_unit_stirling"})
    yield "unit_stirling", deploy(create("unit_gladiator_escort", position=unit_beside))
    yield "unit_royal_west_kents", aura(all_units("friendly", exclude_source=True,
                                                   guard_only=True, unrevealed_covert=False), 2, blitz=True)
    yield "event_aa_barrage", deploy(effect("retreat", target=CHOSEN), stat("defense", own_hq, 2),
                                    required=board(air_only=True, retreatable_only=True))
    yield "event_finest_hour", deploy(*buff(CHOSEN, 1, 1), effect("grant_blitz", target=CHOSEN),
                                     required=board(air_only=True))
    yield "event_for_precision_bombing", deploy(destroy(CHOSEN), required=enemy_unit,
                                               combat={"discount_highest_bomber_attack":True})
    hand_has_space = condition("less_or_equal", left=number("count", query=query("friendly", "hand")), right=8)
    yield "event_night_raid", deploy(when(hand_has_space,
        effect("for_targets", target=target("random", query("enemy", "deck", kind="order", deck_order=True)),
               effects=[fresh_copy(BOUND)])), create("unit_commandos"))
    yield "event_supply_drop", deploy(stat("defense", CHOSEN, 4), effect("grant_guard", target=CHOSEN),
                                     required=board(kinds=["tank", "infantry"]))
    yield "event_blockade", deploy(damage(all_units("enemy", unrevealed_covert=False),
        number("if_less", left=0, right=number("count", query=query(
            "friendly", "deck", tag="subtype.navy", deck_top_only=True)), yes=3, no=2)))
    yield "event_tactical_withdrawal", deploy(effect("retreat", target=CHOSEN),
        when(matching(CHOSEN, board()), heal(CHOSEN), effect("reset_operations", target=CHOSEN)),
        required=board("friendly", "front"))
    yield "event_the_commonwealth", deploy(
        when(condition("less_or_equal", left=30, right=number("defense", target=own_hq)), damage(CHOSEN, 20)),
        when(condition("less_or_equal", left=1, right=number("defense", target=enemy_hq)), draw(4)),
        required=query("any", "board", kind="hq"))
    yield "unit_17_pounder", deploy(pin(CHOSEN),
        when(matching(CHOSEN, board("enemy", kind="tank")), draw()), required=enemy_unit, optional=True)
    yield "unit_albacore", deploy(pin(CHOSEN), damage(CHOSEN, 1),
                                  required=board("enemy", ground_only=True), optional=True)
    yield "unit_skua_mk_ii", deploy(when(matching(CHOSEN, board("enemy")), pin(CHOSEN)),
                                    damage(CHOSEN, 1), required=query("enemy", "board"), optional=True)
    yield "unit_argyllshire_highlanders", on("other_enter_play",
        when(subject(board("friendly", guard_only=True)), *buff(SOURCE, 1, 1)), active_in="board")
    yield "unit_coastal_gun", on("damage", stat("defense", own_hq, number("event_amount")))
    yield "unit_mathilda_mk_ii", on("damage", when(subject(board()), pin(SUBJECT)))
    yield "unit_lancaster_biii", on("damage", when(subject(query("enemy", "board", kind="hq")),
        effect("kredit_cost", target=target("all", enemy_hand), amount=1)))
    enemy_orders = query("enemy", "hand", kind="order")
    yield "unit_black_watch", dict(effects=[
        trigger("enter_play", effect("sourced_kredit_cost", target=target("all", enemy_orders), amount=2)),
        trigger("leave_board", effect("sourced_kredit_cost", target=target("all", enemy_orders), amount=0, remove=True)),
        *(trigger(hook, when(subject(enemy_orders), effect("sourced_kredit_cost", target=SUBJECT, amount=2)),
                  active_in="board") for hook in ("other_drawn", "other_spawn_hand")),
    ])
    pinned_unit = {"kind":"id", "value":memory("base_sexton_target")}
    yield "unit_sexton", dict(targeting=enemy_unit, targeting_optional=True, effects=[
        trigger("deploy", when(condition("exists", target=CHOSEN), pin(CHOSEN),
                remember("base_sexton_target", number("card_id", target=CHOSEN)))),
        trigger("start_turn", when(matching(pinned_unit, board()), pin(pinned_unit)), active_in="board", turn_side="friendly"),
        trigger("after_leave_board", remember("base_sexton_target", None)),
        trigger("other_leave_board", when(equals(memory("base_sexton_target"), number("card_id", target=SUBJECT)),
                remember("base_sexton_target", None)), active_in="board"),
    ])
    yield "unit_1st_airlanding_brigade", deploy(effect("retreat", target=CHOSEN),
        when(condition("not", condition=condition("any", query=board(area="front"))),
             effect("grant_blitz", target=SOURCE)), required=board(area="front"), optional=True)
    yield "unit_hudson", dict(effects=[
        trigger("other_death", when(equals(number("card_id", target=INSTIGATOR),
                                         number("card_id", target=SOURCE)),
                                   effect("keyword", target=SOURCE, keyword="fury", enabled=True)),
                active_in="board"),
        trigger("end_turn", effect("keyword", target=SOURCE, keyword="fury", enabled=False), active_in="board"),
    ])
    yield "event_rescue_mission", dict(**on("other_death", when(armed,
        when(matching(INSTIGATOR, query("enemy", "any")),
             when(subject(board("friendly", "any")),
                  effect("trigger_countermeasure", target=SOURCE, instigator=INSTIGATOR),
                  fresh_copy(SUBJECT), fresh_copy(SUBJECT)))), active_in="hand"), combat=counter)
    yield "event_unexpected_resistance", dict(**on("other_move_to_frontline", when(armed,
        when(subject(board("enemy", "front")),
             when(condition("not", condition=condition("pinned", target=SUBJECT)),
                  when(subject(board("enemy", "front", blitz=True)), fire_counter, destroy(SUBJECT),
                       otherwise=[when(subject(board("enemy", "front", pinnable_only=True)),
                                        fire_counter, pin(SUBJECT))])))), active_in="hand"), combat=counter)

    # USA
    yield "event_enemy_spotted", dict(**on("frontline_changed", when(armed,
        when(subject(board("enemy", "front")), fire_counter, draw(3))),
        active_in="hand", turn_side="enemy"), combat=counter)
    industrial_count = "industrial_might_entries"
    yield "event_industrial_might", dict(effects=[
        trigger("other_enter_play", when(subject(board("friendly")),
            when(condition("less_or_equal", left=number("event_method"), right=4), remember(
                industrial_count, number("add", left=memory(industrial_count), right=1)))), active_in="any"),
        trigger("deploy", draw(memory(industrial_count))),
        trigger("end_turn", remember(industrial_count, None), active_in="any", turn_side="any"),
    ])
    hand_units = board("friendly", "hand")
    mobilization = ["mobilization_first", "mobilization_second"]
    selected_unit = {"kind": "saved"}
    def remembered_card(key):
        return {"kind": "id", "value": memory(key)}
    yield "event_mobilization", dict(effects=[
        trigger("deploy", *(effect("for_targets", target=target("random", board("friendly", "deck")),
            effects=[remember(key, number("card_id", target=BOUND)), effect("draw_cards", target=BOUND)])
            for key in mobilization), begin("mobilization_turn")),
        trigger("end_turn", when(equals(memory("mobilization_turn"), number("turn")),
            *(when(matching(remembered_card(key), hand_units), effect("discard_cards", target=remembered_card(key)))
              for key in mobilization), *(remember(key, None) for key in mobilization),
            remember("mobilization_turn", None)), active_in="discard"),
    ])
    yield "event_overwhelming_force", deploy(effect("hand_target", query=hand_units, effects=[
        effect("discard_cards", target=selected_unit),
        *buff(CHOSEN, number("attack", target=selected_unit), number("defense", target=selected_unit)),
    ]), required=board("friendly", kinds=["infantry", "tank"], hand_required=hand_units))
    patton_turn = "patton_turn"
    patton_active = equals(memory(patton_turn), number("turn"))
    friendly_unit_cards = all_units("friendly", "any")
    def patton_cost(to, remove=False):
        return effect("sourced_kredit_cost", target=to, amount=-1, remove=remove)
    yield "event_patton", dict(effects=[
        trigger("deploy", begin(patton_turn), patton_cost(target("all", hand_units))),
        *(trigger(event, when(patton_active, when(subject(hand_units),
              patton_cost(SUBJECT, remove=True), patton_cost(SUBJECT))), active_in="discard")
          for event in ("other_reset", "other_spawn_hand", "other_drawn")),
        trigger("other_played_from_hand", when(patton_active, when(subject(board("friendly")),
            effect("keyword", target=SUBJECT, keyword="blitz", enabled=True))), active_in="discard"),
        trigger("end_turn", when(patton_active, patton_cost(friendly_unit_cards, remove=True),
            effect("keyword", target=friendly_units, keyword="blitz", enabled=False),
            remember(patton_turn, None)), active_in="discard"),
    ])
    attack_from_front = "battalion_attack_from_front"
    yield "unit_463rd_battalion", dict(effects=[
        trigger("before_attack", when(matching(SOURCE, board("friendly", "front")),
                remember(attack_from_front, 1), otherwise=[remember(attack_from_front, 0)])),
        trigger("after_attack", when(equals(memory(attack_from_front), 1),
            damage(target("random", query("enemy", "support", unrevealed_covert=False)), 1),
            otherwise=[damage(target("random", board("enemy", "front", unrevealed_covert=False)), 1)])),
    ])
    yield "unit_8th_cavalry_regiment", dict(combat={"protect_headquarters_on_own_turn": True})
    yield "unit_b_26_marauder", dict(combat={"repeat_friendly_deployment": True})
    yield "unit_m1_155mm_long_tom", on("after_attack", effect("repeat", count=3, effects=[
        damage(target("random", query("enemy", "board", unrevealed_covert=False)), 1)]))
    yield "unit_m26_pershing", dict(combat={"protect_headquarters_in_front": True})
    howitzer_target = "howitzer_target"
    yield "unit_t19_howitzer", dict(effects=[
        trigger("before_attack", when(subject(board("enemy", guard_only=True)),
            effect("lose_guard", target=SUBJECT), remember(howitzer_target, number("card_id", target=SUBJECT)))),
        trigger("end_turn", when(condition("memory_exists", target=SOURCE, key=howitzer_target),
            when(matching(remembered_card(howitzer_target), board("enemy", suppressed=False)),
                 effect("grant_guard", target=remembered_card(howitzer_target))),
            remember(howitzer_target, None)), active_in="any"),
    ])
    yield "unit_us_signal_corps", dict(combat={"reduce_headquarters_damage": True})
    yield "event_air_defense", dict(**on("other_before_attack", when(armed,
        when(subject(enemy_unit), fire_counter, when(subject(board("enemy", air_only=True)),
            destroy(SUBJECT), otherwise=[damage(SUBJECT, 3)]))), active_in="hand"), combat=counter)
    yield "event_in_the_navy", dict(**on("other_before_attack", when(armed,
        when(subject(enemy_unit), when(matching(CHOSEN, board("friendly")), fire_counter,
            *buff(CHOSEN, 1, 2)))), active_in="hand"), combat=counter)
    yield "event_awoken_giant", dict(targeting=board("enemy", "front"), effects=[
        trigger("deploy", damage(CHOSEN, 2)),
        trigger("other_death", when(equals(number("card_id", target=INSTIGATOR),
                                         number("card_id", target=SOURCE)), draw()), active_in="discard"),
    ])
    yield "event_cadet_nurse_corps", deploy(effect("for_each", query=board("friendly", unrevealed_covert=False),
                                               effects=[heal(BOUND), *buff(BOUND, 1, 1)]))
    yield "event_death_from_above", deploy(destroy(enemy_rand))
    yield "event_for_freedom", deploy(*buff(CHOSEN, 1, 1), draw(), required=board())
    yield "event_gunship", deploy(damage(CHOSEN, 2), stat("defense", own_hq, 2),
                                  required=query("enemy", "support"))
    yield "event_land_of_the_free", deploy(effect("operation_base", target=CHOSEN, value=0), required=board())
    yield "event_naval_bombardment", deploy(send_to_hand(CHOSEN), required=board(),
                                           combat={"discount_enemy_frontline":2})
    yield "event_strategic_bombing", deploy(damage(target("all", query("enemy", "support", unrevealed_covert=False)), 3),
                                           effect("extra_slot", side="enemy", gain=False))
    yield "event_supply_chain", dict(effects=[
        trigger("deploy", draw()),
        trigger("discarded", effect("repeat", count=2, effects=[
            when(hand_has_space, create("event_supply_chain", "hand"),
                 effect("kredit_cost", target=CREATED, amount=1, set=True))])),
    ])
    yield "event_uncle_sam", deploy(effect("for_targets", target=target("random", query("friendly", "hand", units_only=True)),
                                          effects=[fresh_copy(BOUND)]))
    friendly_infantry = board("friendly", kind="infantry", unrevealed_covert=False)
    infantry_count = number("count", query=friendly_infantry)
    yield "event_unity_is_strength", deploy(*buff(CHOSEN, infantry_count, infantry_count), required=friendly_infantry)
    yield "event_patriotic_zeal", deploy(stat("attack", CHOSEN, number("attack", target=CHOSEN)),
                                        stat("defense", CHOSEN, number("defense", target=CHOSEN)),
                                        required=board("friendly"))
    yield "event_the_alliance", deploy(*buff(all_units("friendly", not_faction="USA", unrevealed_covert=False), 2, 2))
    yield "event_the_war_machine", deploy(new_slot)
    yield "event_war_bonds", dict(effects=[
        trigger("deploy", new_slot, new_slot, remember("base_war_bonds_turn", number("turn"))),
        trigger("start_turn", when(condition("memory_exists", target=SOURCE, key="base_war_bonds_turn"),
            when(equals(number("add", left=memory("base_war_bonds_turn"), right=2), number("turn")),
                 remember("base_war_bonds_turn", None), draw())), turn_side="friendly", active_in="discard"),
    ])
    yield "event_we_can_do_it", deploy(stat("defense", friendly_units, 3), stat("defense", own_hq, 3), draw())
    yield "unit_101st_airborne", deploy(damage(CHOSEN, 2), required=query("enemy", "support"), optional=True)
    yield "unit_99th_infantry", deploy(when(frontline_owned, *buff(CHOSEN, 2, 2)),
                                      required=board("friendly", exclude_source=True, friendly_frontline_required=True), optional=True)
    yield "unit_a_24_banshee", deploy(damage(CHOSEN, number("kredits", side="friendly")),
                                     required=enemy_unit, optional=True)
    yield "unit_b_17", deploy(destroy(enemy_rand))
    yield "unit_b_25_mitchell", deploy(damage(enemy_rand, 3))
    yield "unit_brewster_f2a", aura(SOURCE, 1, source_in_front=True)
    yield "unit_corsair_f4u_1d", on("death", destroy(enemy_rand))
    yield "unit_10th_engineering_battalion", aura(adjacent_ground, 2)
    yield "unit_a20_havoc", deploy(effect("temporary", target=all_units("friendly", kind="bomber",
                                                                        unrevealed_covert=False), operation=-2))
    yield "unit_f4f_wildcat", on("move_to_frontline", create("unit_brewster_f2a", "front", position=unit_beside))
    yield "unit_grumman_hellcat2", on("before_attack", *buff(SOURCE, 1, 1), active_in="board")
    yield "unit_m24_chaffee", on("move_to_frontline", fresh_copy(SOURCE, "front", position=unit_beside))
    yield "unit_m36_destroyer", dict(combat={"discard_to_support_from_enemy":True})
    yield "unit_m4_sherman", deploy(when(condition("any", query=board("friendly", "front",
                                faction="USA", unrevealed_covert=False)), draw(2)))
    yield "unit_m7_priest", deploy(when(frontline_owned, *buff(SOURCE, 1, 1)))
    yield "unit_m8_greyhound", aura(all_units("friendly", "support", unrevealed_covert=False), 1, source_in_front=True)
    yield "unit_p38_lightning", aura(all_units("friendly", kind="bomber", unrevealed_covert=False), 2)
    yield "unit_p51_mustang", deploy(damage(target("random", board("enemy", air_only=True, unrevealed_covert=False)), 5))
    yield "unit_tbf_avanger", deploy(destroy(target("random", board("enemy", min_defense_expr=5, unrevealed_covert=False))))
    yield "unit_p40n", on("other_played_from_hand", when(subject(enemy_unit),
        effect("operation_cost", target=SUBJECT, amount=2)), active_in="board")
    yield "unit_p47d_thunderbolt", on("other_death", when(subject(board("enemy", "any")),
        when(equals(number("card_id", target=INSTIGATOR), number("card_id", target=SOURCE)), draw())),
        active_in="board")

    # Germany
    yield "event_annihilation", deploy(destroy(CHOSEN), discard_enemy, required=board("enemy", max_cost=5))
    hipper_rules = ["no_start_slot", "no_start_draw"]
    yield "event_admiral_hipper", dict(targeting=board(), effects=[
        trigger("deploy", send_to_hand(CHOSEN), begin("base_hipper_turn"),
                *(effect("gameplay_rule", side="enemy", restriction=rule, enabled=True) for rule in hipper_rules)),
        trigger("start_turn", when(next_turn("base_hipper_turn", 1), remember("base_hipper_turn", None),
                *(effect("gameplay_rule", side="enemy", restriction=rule, enabled=False) for rule in hipper_rules)),
                turn_side="enemy", active_in="discard"),
    ])
    yield "event_blitzkrieg", deploy(effect("temporary", target=all_units("friendly", "front", unrevealed_covert=False),
                                           attack=3, operation=-1))
    yield "event_breakthrough", deploy(damage(CHOSEN, 3),
        when(matching(CHOSEN, query("any", "discard", destroyed_on_turn=number("turn"), destroyed_by_source=True)),
             effect("temporary", target=friendly_units, operation=-1)), required=board())
    dive_target = {"kind": "id", "value": memory("dive_bombing_target")}
    yield "event_dive_bombing", dict(targeting=enemy_unit, effects=[
        trigger("deploy", damage(CHOSEN, 1), when(matching(CHOSEN, board(min_attack=1)),
            remember("dive_bombing_target", number("card_id", target=CHOSEN)), begin("dive_bombing_turn"),
            effect("sourced_attack", target=CHOSEN, amount=number("multiply",
                left=-1, right=number("attack", target=CHOSEN))))),
        trigger("start_turn", when(next_turn("dive_bombing_turn", 2),
            effect("sourced_attack", target=dive_target, amount=0, remove=True),
            remember("dive_bombing_turn", None), remember("dive_bombing_target", None)),
            active_in="discard", turn_side="friendly"),
    ])
    yield "event_encirclement", deploy(fresh_copy(CHOSEN, "front", give_blitz=True),
                                      required=board("friendly", "front", max_cost=3))
    combined_count = 0
    for troop in GROUND + AIR:
        present = number("count", query=board("friendly", kind=troop, unrevealed_covert=False))
        combined_count = number("add", left=combined_count,
                                right=number("if_less", left=0, right=present, yes=1, no=0))
    yield "event_combined_arms", deploy(*buff(CHOSEN, combined_count, combined_count),
                                        required=board("friendly", kind="tank"))
    yield "event_reichsbank", dict(effects=[
        trigger("deploy", begin("base_reichsbank_turn")),
        trigger("start_turn", when(next_turn("base_reichsbank_turn", 2),
            effect("kredits", side="friendly", amount=5), effect("restrict_orders", side="friendly", enabled=True)),
            active_in="discard", turn_side="friendly"),
        trigger("end_turn", when(next_turn("base_reichsbank_turn", 2), remember("base_reichsbank_turn", None),
            effect("restrict_orders", side="friendly", enabled=False)), active_in="discard", turn_side="friendly"),
    ])
    yield "event_reinforcements", deploy(heal(friendly_units), draw())
    yield "event_tactical_strike", deploy(when(matching(CHOSEN, board(area="support")), damage(CHOSEN, 4),
                                 otherwise=[damage(CHOSEN, 2)]), required=board())
    yield "event_u_375", deploy(effect("bind", target=target("random", query("enemy", "hand", max_total_cost=5)),
                                      effects=[effect("discard", target=BOUND)]))
    yield "event_wolfpack", deploy(send_to_hand(CHOSEN), discard_enemy, required=board())
    yield "unit_4_pioneer", deploy(stat("defense", all_units("friendly", "front", ground_only=True,
                                                            unrevealed_covert=False, exclude_source=True), 1))
    nachschub_flag = "nachschub_paid"
    yield "unit_158_nachschub", dict(effects=[
        trigger("other_death", when(subject(query("enemy", "any")),
            when(either(source_on_board, self_killed, equals(number("self_also_destroyed"), 1)),
                when(condition("not", condition=condition("memory_exists", target=SOURCE, key=nachschub_flag)),
                     effect("kredits", side="friendly", amount=2), remember(nachschub_flag, 1)))),
            active_in="any", turn_side="friendly"),
        *(trigger(hook, remember(nachschub_flag, None), active_in="any", turn_side="friendly")
          for hook in ("end_turn", "reset", "suppressed")),
    ])
    yield "unit_3_fallschirmjager", on("start_turn",
        when(matching(SOURCE, board("friendly", "front")),
             stat("attack", SOURCE, number("count", query=board("friendly", "front", kind="tank"))),
             otherwise=[stat("attack", SOURCE, number("count", query=board("friendly", "support", kind="tank")))]),
        active_in="board", turn_side="friendly")
    yield "unit_comet", on("end_turn", send_to_hand(SOURCE), active_in="board", turn_side="friendly")
    yield "unit_dornier_do_217", dict(effects=[
        trigger("other_death", when(subject(board(area="any")), when(self_killed, discard_enemy)), active_in="any"),
        trigger("damage", when(equals(number("card_id", target=SOURCE), number("card_id", target=SUBJECT)),
            when(condition("less_or_equal", left=number("defense", target=SOURCE), right=0), discard_enemy))),
    ])
    yield "unit_ju_87_stuka", on("damage", when(subject(query("enemy", "board", kind="hq")), discard_enemy))
    yield "unit_marder_iii_h", on("before_other_death", when(either(source_on_board, self_killed),
        when(matching(INSTIGATOR, board("friendly", "any")), when(subject(board("enemy", "any")),
            effect("draw_selected", query=query("friendly", "deck", units_only=True), count=1)))))
    yield "unit_panther", dict(combat={"enemy_order_untargetable": True})
    yield "unit_panzergrenadier", dict(combat={"move_and_attack": True})
    yield "unit_panzerzug_6", deploy(create("unit_panzergrenadier", give_blitz=True),
                                     create("unit_panzergrenadier", give_blitz=True))
    yield "unit_panzer_iii_e", aura(SOURCE, number("distinct_kinds", side="friendly"))
    yield "unit_panzer_iii_l", aura(all_units("friendly", kind="tank", blitz=True, exclude_source=True), 2)
    yield "unit_sd_kfz222x", aura(adjacent_ground, 1)
    yield "unit_railway_gun_leopold", deploy(send_to_hand(all_units("enemy", unrevealed_covert=False)))
    for name, actions in (
        ("event_airstrike_new", [send_to_hand(SUBJECT), discard_enemy]),
        ("event_careless_talk", [damage(SUBJECT, 3)]),
        ("event_from_the_deep", [destroy(SUBJECT)]),
    ):
        yield name, dict(**on("other_played_from_hand", when(armed,
            when(subject(enemy_unit), fire_counter, *actions)), active_in="hand"), combat=after_play_counter)
    yield "event_missing", dict(**on("other_move_to_frontline", when(armed,
        when(subject(board("enemy", "front")), fire_counter, destroy(SUBJECT))), active_in="hand"),
        combat=counter)

    # Soviet
    other_tanks = all_units("friendly", kind="tank", exclude_source=True, unrevealed_covert=False)
    yield "unit_su_152", deploy(stat("attack", other_tanks, 1),
                               effect("grant_armor", target=other_tanks, amount=1))
    enemy_air = board("enemy", air_only=True, unrevealed_covert=False)
    all_enemy_air = target("all", enemy_air)
    def air_tax(to, remove=False):
        return effect("sourced_operation_cost", target=to, amount=2, remove=remove)
    yield "unit_light_anti_air_battery", dict(effects=[
        trigger("enter_play", air_tax(all_enemy_air)),
        trigger("leave_board", air_tax(all_enemy_air, remove=True)),
        trigger("other_enter_play", when(subject(enemy_air), air_tax(SUBJECT)), active_in="board"),
        trigger("other_leave_board", when(subject(enemy_air), air_tax(SUBJECT, remove=True)), active_in="board"),
        trigger("other_operation_buffs_reset", when(subject(enemy_air), air_tax(SUBJECT)), active_in="board"),
    ])
    yield "unit_is_i", on("after_leave_board", when(matching(SOURCE, query("friendly", "hand")),
                                                 fresh_copy(SOURCE, "support")))
    yield "unit_13th_rifle_regiment", on("death", effect("create_random", side="friendly", zone="hand",
                                                       pool=soviet_infantry))
    zhukov_target = "zhukov_drawn_unit"
    zhukov_matches = equals(memory(zhukov_target), number("card_id", target=SUBJECT))
    yield "event_zhukov", dict(effects=[
        trigger("deploy", effect("for_targets", target=target("random", board("friendly", "deck",
                faction="Soviet", kind="infantry")), effects=[effect("draw_cards", target=BOUND),
                when(matching(BOUND, board("friendly", "any", unrevealed_covert=False)),
                    remember(zhukov_target, number("card_id", target=BOUND)))])),
        trigger("other_played_from_hand", when(zhukov_matches, when(subject(board()),
            *buff(SUBJECT, 1, 1), effect("keyword", target=SUBJECT, keyword="blitz", enabled=True),
            remember(zhukov_target, None))), active_in="discard"),
        trigger("other_reset", when(zhukov_matches, remember(zhukov_target, None)), active_in="discard"),
    ])
    yield "event_no_surrender", deploy(effect("repeat", count=number("subtract", left=5,
        right=number("count", query=query("friendly", "support"))),
        effects=[create("unit_light_infantry", give_blitz=True)]))
    yield "event_mother_russia", deploy(effect("for_targets", target={"kind": "destroyed_this_turn",
        "faction": "Soviet"}, effects=[fresh_copy(BOUND), effect("mark_hand_seen", target=CREATED)]))
    yield "event_arctic_convoy", deploy(effect("draw_selected",
        query=query("friendly", "deck", units_only=True, registration_order=True), count=2))
    final_target = {"kind": "id", "value": memory("base_final_push_target")}
    yield "event_final_push", dict(targeting=board("friendly"), effects=[
        trigger("deploy", stat("attack", CHOSEN, 3),
                remember("base_final_push_target", number("card_id", target=CHOSEN))),
        trigger("end_turn", when(matching(final_target, board()), destroy(final_target)), active_in="discard",
                turn_side="friendly"),
        trigger("other_leave_board", when(equals(memory("base_final_push_target"), number("card_id", target=SUBJECT)),
            remember("base_final_push_target", None)), active_in="discard"),
    ])
    yield "event_order_no_227", deploy(effect("for_each", query=board("friendly", faction="Soviet",
        damaged_only=True, unrevealed_covert=False), effects=[heal(BOUND), stat("attack", BOUND, 2)]))
    yield "event_patriotic_war", deploy(*(effect("set_stat", target=hq, stat="defense", value=12)
                                          for hq in (own_hq, enemy_hq)))
    reserves_count = number("memory", target=own_hq, key="reserves_count")
    yield "event_reserves", deploy(effect("repeat", count=number("add", left=2, right=reserves_count),
                                          effects=create_seen_in_hand("unit_light_infantry")),
                                    effect("memory", target=own_hq, key="reserves_count",
                                           value=number("add", left=reserves_count, right=1)))
    yield "event_scorched_earth", deploy(effect("operation_base", target=all_units(unrevealed_covert=False), value=4))
    yield "event_siberian_transfer", deploy(create("unit_t_34eot"))
    yield "event_war_production", deploy(effect("kredits", side="friendly", amount=2),
        effect("discard", target=target("all", query("friendly", "hand", kind="order"))))
    light_infantry = query("friendly", "hand", card="card_unit_light_infantry")
    workers_count = memory("base_workers_count")
    yield "event_workers_unite", deploy(remember("base_workers_count", number("count", query=light_infantry)),
        effect("discard", target=target("all", light_infantry)),
        effect("kredits", side="friendly", amount=workers_count), draw(workers_count),
        remember("base_workers_count", None))
    yield "unit_16th_rifles", on("start_turn", *buff(SOURCE, 1, 1), active_in="board", turn_side="friendly")
    yield "unit_6th_airborne", deploy(create("unit_t_34eot"))
    yield "unit_85mm_d44", on("damage", when(subject(board()),
        pin({"kind":"neighbors", "target":SUBJECT, "include_self":True})))
    yield "unit_93rd_guards", on("death", create("unit_2nd_motor",
        position=number("add", left=number("position", target=own_hq), right=1)))
    yield "unit_95th_rifles", deploy(damage(CHOSEN, 1), damage(own_hq, 1), required=board(), optional=True)
    yield "unit_i_15_chaika", on("death", create("unit_i_16_ishak"))
    yield "unit_isu_152", deploy(destroy(all_units(damaged_only=True, exclude_source=True, unrevealed_covert=False)))
    yield "unit_kv_1_1941", on("other_drawn", when(subject(enemy_hand), damage(enemy_hq, 2)), active_in="board")
    yield "unit_a20_soviet", dict(combat={"discount_friendly_faction":"USA"})
    yield "unit_35th_rifles", dict(combat={"discount_when_friendly_unit_lost":True})
    yield "unit_armored_train", dict(**on("end_turn", when(matching(SOURCE, board("friendly", "front")),
        create("unit_light_infantry", "front"), otherwise=[create("unit_light_infantry")]),
        active_in="board", turn_side="friendly"), combat={"cannot_attack": True})
    yield "unit_b4_203mm_howitzer", on("damage", when(subject(board()),
        effect("temporary", target=SUBJECT, attack=-3)))
    yield "unit_katyusha", on("after_attack", when(subject(query("any", "board", min_defense_expr=1)),
        effect("random_branch", branches=[[], [damage(SUBJECT, 1)]])))
    yield "unit_yak_3", deploy(when(condition("any", query=board("friendly", not_faction="Soviet",
        unrevealed_covert=False)), stat("attack", SOURCE, 1),
        effect("keyword", target=SOURCE, keyword="ambush", enabled=True)))
    yield "unit_yak_9", on("death", effect("draw_selected", query=query("friendly", "deck", faction="Soviet"), count=1))
    for name in ("unit_756th_regiment", "unit_sturmovik"):
        yield name, dict(combat={"excess_damage": True})
    yield "unit_t_34eot", on("end_turn",
        when(matching(SOURCE, board("friendly")), destroy(SOURCE), otherwise=[
            when(matching(SOURCE, query("friendly", "hand")), effect("discard", target=SOURCE))
        ]), active_in="any")
    yield "unit_t_34_85", on("before_other_played_from_hand",
        when(subject(query("enemy", "any", kind="order")),
             when(condition("exists", target=CHOSEN),
                  when(equals(number("card_id", target=SOURCE), number("card_id", target=CHOSEN)), draw()))),
        active_in="board")
    yield "unit_2nd_motor", dict(combat={"damage_bonus": [dict(kinds=GROUND + AIR, amount=2,
                                                              attack_or_fight_only=True, against_blitz_only=True)]})

    # Japan
    yield "unit_ki_27_nate", on("death", effect("create_random", side="friendly",
        zone="hand", pool=reviewed_random_pool("card_unit_ki_27_nate", nate_candidates)))
    sasebo_flag = "sasebo_friendly_navy_play"
    friendly_navy = query("friendly", "any", tag="subtype.navy")
    yield "unit_5th_sasebo_snlf", dict(effects=[
        trigger("before_other_played_from_hand", when(subject(friendly_navy),
            remember(sasebo_flag, 1), otherwise=[remember(sasebo_flag, None)]), active_in="board"),
        trigger("other_played_from_hand", when(condition("memory_exists", target=SOURCE, key=sasebo_flag),
            remember(sasebo_flag, None), *buff(SOURCE, 1, 1)), active_in="board"),
        trigger("countermeasure_triggered", when(subject(friendly_navy), *buff(SOURCE, 1, 1)),
                active_in="board", turn_side="enemy"),
        trigger("death", effect("shuffle_deck", side="friendly"), draw()),
    ])

    for name, kinds, amount, factor, attacks_only in (
        ("unit_88_mm_flak", ["tank", *AIR], 0, 2, False),
        ("unit_m18_hellcat", ["tank"], 0, 2, False),
        ("unit_m3_stuart", ["infantry"], 4, 0, True),
        ("unit_m4_sherman_flam", ["infantry", "hq"], 4, 0, True),
        ("unit_p40_warhawk", [*GROUND, "hq"], 3, 0, True),
        ("unit_pak_38_vs_2", ["tank"], 0, 3, False),
        ("unit_stug_iii", ["tank"], 0, 2, False),
        ("unit_stug_iv", ["tank"], 0, 2, False),
        ("unit_45mm_anti_tank_gun", ["tank"], 2, 0, True),
        ("unit_t_34_flame", ["infantry", "hq"], 0, 2, True),
    ):
        yield name, dict(combat={"damage_bonus": [dict(kinds=kinds, amount=amount, factor=factor,
                                                       attack_or_fight_only=attacks_only)]})


def allegiance_recipes():
    friendly = board("friendly", unrevealed_covert=False)
    enemy_unit = board("enemy")
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    enemy_board = target("random", query("enemy", "board", unrevealed_covert=False))
    hand_units = board("friendly", "deck")
    armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
    fire_counter = effect("trigger_countermeasure", target=SOURCE)

    def damage(to, amount):
        return effect("damage", target=to, amount=amount)

    def advance_restriction(restriction, event="deploy", expiry="end_turn"):
        key = f"{restriction}_turn"
        return dict(suppression_exceptions=[expiry], effects=[
            trigger(event, remember(key, number("turn")),
                    effect("gameplay_rule", side="enemy", restriction=restriction, enabled=True)),
            trigger(expiry, when(condition("memory_exists", target=SOURCE, key=key),
                    when(equals(number("add", left=memory(key), right=1), number("turn")),
                         effect("gameplay_rule", side="enemy", restriction=restriction, enabled=False),
                         remember(key, None))), turn_side="enemy", active_in="any"),
        ])

    def create_seen(name):
        return [create(name, "hand"), effect("mark_hand_seen", target=CREATED)]

    # Britain
    yield "event_aerial_reconaissance", dict(**on("other_played_from_hand", when(armed,
        when(subject(enemy_unit), fire_counter, effect("for_each", query=query("friendly", "hand", kind="order"),
            effects=[when(condition("less_or_equal", left=2, right=number("kredit_cost", target=BOUND)),
                          effect("kredit_cost", target=BOUND, amount=-1))]))), active_in="hand", turn_side="enemy"),
        combat={"countermeasure": True, "counter_after_play": True})
    yield "unit_manchester_ia", deploy(*create_seen("event_for_precision_bombing"))
    yield "unit_no43_commando", on("other_played_from_hand", when(subject(query("friendly", "any", kind="order")),
        damage(enemy_board, 2)), active_in="board")
    yield "unit_qf_40mm_mk_iii", deploy(when(condition("less_or_equal", left=1,
        right=number("hq_damage_this_turn", side="enemy")), create("unit_qf_40mm_mk_iii")))
    yield "event_merchant_navy", dict(**on("other_before_attack", when(armed,
        when(subject(board("enemy", retreatable_only=True)), effect("trigger_countermeasure", target=SOURCE,
             stop_further_actions=True), effect("retreat", target=SUBJECT))),
        active_in="hand", turn_side="enemy"), combat={"countermeasure": True})
    tempest_buff = effect("sourced_attack", target=SOURCE, amount=4)
    remove_tempest_buff = effect("sourced_attack", target=SOURCE, amount=0, remove=True)
    yield "unit_tempest_mk_v", dict(effects=[
        trigger("enter_play", tempest_buff, turn_side="enemy"),
        trigger("start_turn", tempest_buff, active_in="board", turn_side="enemy"),
        trigger("end_turn", remove_tempest_buff, active_in="board", turn_side="enemy"),
        trigger("leave_board", remove_tempest_buff),
    ])

    # Germany
    unit_types = 1
    for kind in GROUND + AIR:
        unit_types = number("add", left=unit_types, right=number("if_less", left=0,
            right=number("count", query=board("friendly", kind=kind, unrevealed_covert=False)), yes=1, no=0))
    yield "event_joint_operation", deploy(damage(CHOSEN, unit_types), required=board())
    yield "unit_141_gebirgsjager", dict(combat={"enemy_order_untargetable": True, "alpine": True})
    yield "unit_tiger_i_e", dict(combat={"enemy_order_untargetable": True})
    yield "event_lurking_danger", deploy(effect("draw_selected", query=query("friendly", "deck", countermeasure=True), count=2))
    yield "event_retaliation", dict(**on("other_damage", when(armed,
        when(subject(query("friendly", "board", kind="hq")), when(matching(INSTIGATOR, query("enemy", "any")),
             effect("trigger_countermeasure", target=SOURCE, instigator=INSTIGATOR), damage(enemy_hq, number("event_amount"))))),
        active_in="hand", turn_side="enemy"), combat={"countermeasure": True})
    yield "unit_25_panzergrenadier", on("move_to_frontline", effect("grant_guard", target=SOURCE))
    yield "unit_heinkel_he_219", deploy(effect("fight", target=CHOSEN), required=enemy_unit, optional=True)
    def supporting_types(row):
        count = 0
        for kind in ("infantry", "artillery", *AIR):
            count = number("add", left=count, right=number("if_less", left=0,
                right=number("count", query=board("friendly", row, kind=kind, unrevealed_covert=False)), yes=1, no=0))
        return buff(CHOSEN, count, count)
    yield "unit_henschel_hs_126", deploy(when(matching(CHOSEN, board("friendly", "front")),
        *supporting_types("front"), otherwise=supporting_types("support")),
        required=board("friendly", kind="tank"), optional=True)
    yield "unit_hummel", deploy(when(condition("any", query=board("friendly", kind="tank", unrevealed_covert=False)),
        effect("retreat", target=CHOSEN)), required=board("enemy", retreatable_only=True), optional=True)
    yield "unit_ju_87_b2", deploy(*create_seen("event_dive_bombing"))
    yield "unit_panzer_ii_c", on("other_becoming_veteran", when(subject(friendly), *buff(SUBJECT, 2, 1)), active_in="board")
    yield "unit_stug_iii_g", dict(combat={"ignores_attack_armor": True})
    yield "event_stranglehold", dict(**on("other_played_from_hand", when(armed, when(subject(enemy_unit), fire_counter,
        effect("kredits", side="enemy", amount=number("multiply", left=-1, right=number("kredits", side="enemy"))))),
        active_in="hand", turn_side="enemy"), combat={"countermeasure": True, "counter_after_play": True})
    yield "event_u_99", advance_restriction("no_deployment")
    yield "unit_panther_a", advance_restriction("no_start_draw", event="move_to_frontline", expiry="start_turn")

    # Japan
    yield "event_elusive_force", advance_restriction("no_orders")
    yield "unit_144th_infantry_regiment", on("death", damage(enemy_hq, number("total_slots_lost", side="friendly")))
    yield "unit_kagoshima_regiment", on("before_other_gain_defense", when(subject(query("any", "board", kind="hq")),
        effect("event_reply", value=1)), active_in="board")

    # Soviet
    damaged = number("count", query=board(damaged_only=True, unrevealed_covert=False))
    yield "event_counter_offensive", deploy(*buff(CHOSEN, number("multiply", left=2, right=damaged), damaged),
        required=board(kinds=["infantry", "tank"]))
    yield "event_mud", advance_restriction("no_ground_attack")
    first_choice = equals(number("choose_one"), 0)
    yield "event_men_of_steel", deploy(when(first_choice, effect("grant_armor", target=target("all", friendly),
        amount=1), otherwise=create_seen("event_the_hammer")), choose_one_count=2)
    yield "event_parade", deploy(effect("for_targets", target=target("random", hand_units), effects=[
        effect("draw_cards", target=BOUND), fresh_copy(BOUND)]))
    yield "unit_1271st_rifles", deploy(*create_seen("event_reserves"))
    yield "unit_10th_guards_regiment", dict(combat={"cannot_retreat": True, "cannot_be_suppressed": True})
    yield "event_no_retreat", deploy(*(effect("grant_ability", target=CHOSEN, key=key, bindings=[])
        for key in ("cantRetreat", "cantBeSuppressed")), required=board())
    yield "unit_6th_motor_rifles", dict(combat={"protect_headquarters_on_enemy_turn": True})
    yield "unit_34th_guards", on("other_damage", when(subject(query("friendly", "board", kind="hq")),
        when(matching(INSTIGATOR, query("friendly", "any")), effect("kredit_cost", target=SOURCE, amount=-2))),
        active_in="hand")
    yield "unit_845th_rifles", on("damaged", stat("defense", own_hq, number("event_amount")))
    yield "unit_mig_3", on("countermeasure_triggered", when(subject(query("enemy", "discard", countermeasure=True)),
        effect("kredit_cost", target=SOURCE, amount=-2)), active_in="hand", turn_side="friendly")
    yield "unit_p_40b_tomahawk", on("other_enter_play", when(subject(board("friendly", kind="infantry")),
        *buff(SUBJECT, 1, 1)), active_in="board")
    yield "unit_su_85", dict(effects=[trigger("after_attack", stat("defense", own_hq, 3), active_in="board"),
        trigger("other_after_attack", when(subject(board("friendly", kind="tank", faction="Soviet")),
            stat("defense", own_hq, 3)), active_in="board")])
    first_t70_turn = "t70_first_turn"
    yield "unit_t_70eot", dict(effects=[
        trigger("enter_play", remember(first_t70_turn, number("turn"))),
        trigger("end_turn", when(condition("memory_exists", target=SOURCE, key=first_t70_turn),
            when(condition("less_or_equal", left=number("add", left=memory(first_t70_turn), right=2), right=number("turn")),
                when(matching(SOURCE, board("friendly")), effect("destroy", target=SOURCE)))), active_in="board"),
    ])
    yield "event_mobile_defense", deploy(*(create("unit_t_70eot", position=number("add",
        left=number("position", target=own_hq), right=offset)) for offset in (1, 2)))

    # USA
    yield "event_naval_task_force", deploy(when(first_choice, *create_seen("event_naval_bombardment"),
        otherwise=create_seen("event_supply_shipment")), choose_one_count=2)
    yield "event_counter_strike", dict(**on("other_before_attack", when(armed,
        when(subject(enemy_unit), when(matching(CHOSEN, query("friendly", "board", kind="hq")),
             fire_counter, effect("destroy", target=SUBJECT)))), active_in="hand", turn_side="enemy"),
        combat={"countermeasure": True})
    yield "event_embargo", dict(effects=[
        trigger("deploy", remember("embargo_turn", number("turn"))),
        trigger("start_turn", when(equals(number("add", left=memory("embargo_turn"), right=1), number("turn")),
            effect("kredits", side="enemy", amount=-2), remember("embargo_turn", None)),
            active_in="discard", turn_side="enemy"),
    ])
    yield "event_strategic_planning", deploy(effect("for_each", query=friendly, effects=buff(BOUND,
        number("attack", target=BOUND), number("defense", target=BOUND))))
    yield "event_supply_front", deploy(effect("for_each", query=board(area="front", unrevealed_covert=False),
        effects=[heal(BOUND), *buff(BOUND, 1, 2)]))
    yield "unit_106th_quartermasters", on("extra_slot", when(condition("event_side", side="friendly"),
        when(equals(number("event_amount"), 1), draw())), active_in="board")
    yield "unit_109th_combat_engineers", on("other_move_to_frontline", when(subject(friendly),
        stat("attack", SUBJECT, 1)), active_in="board")
    yield "unit_11th_infantry_regiment", deploy(heal(CHOSEN), *buff(CHOSEN, 1, 1),
        required=board("friendly", exclude_source=True), optional=True)
    spent = memory("spent_on_infantry")
    yield "unit_12th_infantry_regiment", deploy(remember("spent_on_infantry", number("kredits", side="friendly")),
        effect("kredits", side="friendly", amount=number("multiply", left=-1, right=spent)), *buff(SOURCE, spent, spent),
        remember("spent_on_infantry", None))
    yield "unit_a_36_apache", on("before_attack", *buff(all_units("friendly", ground_only=True, unrevealed_covert=False), 1, 1))
    yield "unit_b_25h", deploy(*create_seen("event_gunship"))
    for name, count in (("unit_b_29_super_fortress", 6), ("unit_m8_howitzer", 3)):
        yield name, deploy(effect("repeat", count=count, effects=[damage(enemy_board, 1)]))
    yield "unit_motorized_infantry", on("move_to_frontline", *buff(SOURCE, 1, 1))

    # France
    yield "event_call_to_the_colonies", deploy(when(first_choice, stat("defense", own_hq, 8),
        otherwise=[draw(2)]), choose_one_count=2)
    yield "event_fortified_position", deploy(effect("pin", target=CHOSEN),
        when(matching(CHOSEN, board("enemy", "front")), effect("retreat", target=CHOSEN)), required=enemy_unit)
    non_french = board("friendly", "deck", not_faction="France", deck_order=True)
    yield "event_french_alliance", deploy(effect("for_targets", target=target("first", non_french), effects=[
        fresh_copy(BOUND, "support"), effect("discard_cards", target=BOUND)]))
    bretagne_turn = "bretagne_turn"
    yield "unit_b_26_bretagne", on("before_other_played_from_hand", when(subject(query("friendly", "any", kind="order")),
        when(condition("not", condition=equals(memory(bretagne_turn), number("turn"))),
            remember(bretagne_turn, number("turn")), damage(enemy_hq, number("total_kredit_cost", target=SUBJECT)))),
        active_in="board")
    deployments = 0
    for kind in GROUND + AIR:
        deployments = number("add", left=deployments, right=number("played_count", side="friendly", kind=kind, this_turn=True))
    first_deployment = equals(deployments, 1)
    yield "unit_char_b1_bis", deploy(when(first_deployment, effect("grant_blitz", target=SOURCE)))
    yield "unit_dewoitine_520", dict(combat={"damage_bonus": [{"kinds": AIR, "amount": 2}]})
    yield "unit_french_75", on("other_played_from_hand", when(subject(friendly),
        when(first_deployment, *buff(SUBJECT, 1, 1))), active_in="board")
    yield "unit_hotchkiss_35", on("other_played_from_hand", when(subject(board("friendly", not_faction="France")),
        stat("attack", SOURCE, 1)), active_in="board")
    yield "unit_ii_rmt", on("start_turn", *buff(all_units("friendly", not_faction="France", unrevealed_covert=False), 1, 1),
        active_in="board", turn_side="friendly")

    # Italy
    yield "event_desert_push", deploy(heal(CHOSEN), effect("unpin", target=CHOSEN), required=board(ground_only=True))
    alpine_units = all_units("friendly", alpine=True, unrevealed_covert=False)
    yield "event_eastern_front", deploy(*buff(alpine_units, 1, 1),
        effect("draw_selected", query=board("friendly", "deck", alpine=True), count=1))
    hq_advantage = number("subtract", left=number("defense", target=own_hq), right=number("defense", target=enemy_hq))
    yield "event_spirit_of_rome", deploy(when(condition("less_or_equal", left=1, right=hq_advantage),
        *buff(CHOSEN, hq_advantage, hq_advantage)), required=board("friendly", kind="infantry"))
    yield "unit_185th_folgore", on("other_played_from_hand", when(subject(board("friendly", alpine=True)),
        effect("grant_blitz", target=SUBJECT)), active_in="board")
    yield "unit_2nd_alpini", deploy(when(condition("any", query=board("friendly", alpine=True, exclude_source=True,
        unrevealed_covert=False)), draw()), combat={"alpine": True})
    yield "unit_39th_bologna", on("other_death", when(subject(board("friendly", "any")),
        effect("kredit_cost", target=SOURCE, amount=1)), active_in="hand")
    yield "unit_3rd_alpini", dict(combat={"alpine": True})
    yield "unit_fiat_g55", deploy(when(condition("less_or_equal", left=5, right=hq_advantage), *buff(SOURCE, 2, 2)))
    yield "unit_l6_40", on("death", effect("retreat", target=target("all", friendly)))
    yield "unit_macchi_c202", on("end_turn", when(condition("less_or_equal", left=hq_advantage, right=-1),
        damage(SOURCE, 2)), active_in="board", turn_side="friendly")
    yield "unit_semovente_75_18", dict(combat={"damage_bonus": [{"kinds": ["tank"], "factor": 2}]})
    yield from allegiance_completion_recipes()


def allegiance_completion_recipes():
    first = equals(number("choose_one"), 0)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    friendly_air = board("friendly", air_only=True, unrevealed_covert=False)
    friendly_mobilized = board("friendly", mobilized=True, unrevealed_covert=False)
    enemy_countermeasures = query("enemy", "hand", countermeasure=True)
    enemy_hand = query("enemy", "hand")
    enemy_units = board("enemy", unrevealed_covert=False)

    def damage(to, amount):
        return effect("damage", target=to, amount=amount)

    def resistance(count):
        return effect("create_in_deck", card="card_event_resistance_new", side="enemy", count=count, random_position=True)

    def choose(branch_a, branch_b, targets=None):
        options = dict(choose_one_count=2)
        if targets is not None:
            options["choice_targets"] = targets
        return deploy(when(first, *branch_a, otherwise=branch_b), **options)

    # Britain
    yield "unit_111th_indian_brigade", dict(combat={"hq_defense_bonus": True})
    yield "unit_1st_airborne", dict(**on("start_turn", when(matching(SOURCE, friendly_mobilized),
        when(condition("less_or_equal", left=1, right=number("operation", target=SOURCE)),
             effect("operation_cost", target=SOURCE, amount=-1))), active_in="board"), combat={"mobilize": True})
    yield "unit_cromwell_mk_iv", on("other_pinned", when(subject(enemy_units),
        effect("suppress", target=SUBJECT)), active_in="board")
    yield "unit_royal_ulster_rifles", dict(combat={"escorts_headquarters": True})

    # USA
    fighters = all_units("friendly", kind="fighter", unrevealed_covert=False)
    yield "event_carrier_cover", choose(buff(fighters, 1, 1), [effect("advance_units",
        target=all_units("friendly", "support", kind="fighter", unrevealed_covert=False))])
    yield "event_magic", choose([heal(CHOSEN)], [effect("strip_protection", target=CHOSEN)], [board(), board()])
    yield "event_shore_bombardment", choose([damage(CHOSEN, 3)], buff(CHOSEN, 2, 3), [board(), board()])
    yield "event_strafing", choose([effect("destroy", target=CHOSEN)], [effect("pin", target=all_units(
        area="front", unrevealed_covert=False))], [board(kind="artillery"), None])
    yield "unit_1st_marines", dict(effects=[
        trigger("move_to_frontline", effect("grant_smokescreen", target=own_hq)),
        trigger("before_start_turn", effect("strip_protection", target=own_hq, smoke_only=True), active_in="any"),
    ], suppression_exceptions=["before_start_turn"])
    yield "unit_m4a1", dict(**on("other_discarded", when(subject(query("friendly", "discard")),
        when(matching(INSTIGATOR, query("enemy", "any")), effect("draw_cards", target=SOURCE, seen=True))),
        active_in="deck"), combat={"enemy_order_untargetable": True})
    yield "unit_p_61_black_widow", on("start_turn", effect("temporary", target=target("random", friendly_air),
        immune=True), active_in="board")

    # Germany
    rush_turn = "rush_production_turn"
    yield "event_rush_production", dict(effects=[
        trigger("deploy", remember(rush_turn, number("turn"))),
        trigger("other_played_from_hand", when(equals(memory(rush_turn), number("turn")),
            when(subject(board("friendly", faction="Germany")), effect("modify", target=SUBJECT, attack=2, defense=-1))),
            active_in="discard"),
    ])
    for name in ("event_spoils_of_war", "unit_panzer_iii_h"):
        yield name, deploy(effect("peek_deck", count=3))
    yield "unit_adler_command_vehicle", aura(all_units("friendly", kind="tank", exclude_source=True,
        unrevealed_covert=False), 0, operation=-1)

    # Soviet
    yield "event_barrage", choose([effect("temporary", target=target("all", enemy_units), attack=-4)],
        [damage(CHOSEN, 2)], [None, board(ground_only=True)])
    comrades_key = "juggernaut_unit"
    comrade = {"kind": "id", "value": memory(comrades_key)}
    yield "event_comrades", dict(targeting=board("friendly", kinds=["tank", "infantry"]), effects=[
        trigger("deploy", *buff(CHOSEN, 2, 1), remember(comrades_key, number("card_id", target=CHOSEN))),
        trigger("end_turn", when(matching(comrade, board("friendly", suppressed=False)),
            when(equals(number("attacks_made", target=comrade), 0), effect("destroy", target=comrade))), active_in="discard"),
        *(trigger(event, when(equals(memory(comrades_key), number("card_id", target=SUBJECT)),
            remember(comrades_key, None)), active_in="discard") for event in ("after_other_leave_board", "other_suppressed")),
    ])
    soviet_air = board(air_only=True, faction="Soviet")
    yield "event_veteran_pilots", choose(buff(CHOSEN, 1, 2), [effect("temporary", target=CHOSEN, immune=True)],
        [soviet_air, soviet_air])
    yield "unit_kv_ii", dict(combat={"armor_blocks_orders": True})

    # Japan
    yield "event_imperial_decree", deploy(remember("damage_boost_turn", number("turn")),
        remember("damage_boost_dealer", None), combat={"boost_next_damage_order": True})
    def zeke_tax(to, remove=False):
        return effect("sourced_kredit_cost", target=to, amount=0 if remove else 2, remove=remove)
    yield "unit_a6m3_zeke", dict(effects=[
        trigger("enter_play", zeke_tax(target("all", enemy_countermeasures))),
        trigger("leave_board", zeke_tax(target("all", enemy_countermeasures), remove=True)),
        *(trigger(event, when(subject(enemy_countermeasures), zeke_tax(SUBJECT, remove=True), zeke_tax(SUBJECT)),
                  active_in="board") for event in ("other_drawn", "other_spawn_hand", "other_reset")),
    ])

    # France
    yield "event_resistance_new", deploy(effect("kredits", side="friendly", amount=-1), damage(own_hq, 1),
        effect("pin", target=target("random", board("friendly", pinnable_only=True, unrevealed_covert=False))), draw(),
        combat={"auto_play": True})
    yield "event_frappe", deploy(effect("destroy", target=CHOSEN), required=board(max_defense=3, hand_required=friendly_mobilized))
    excess = number("subtract", left=number("event_amount"), right=number("defense", target=SUBJECT))
    yield "event_arming_resistance", dict(targeting=board(), effects=[
        trigger("deploy", damage(CHOSEN, 5)),
        trigger("before_deal_damage", when(subject(board("any", "any")),
            when(condition("less_or_equal", left=1, right=excess), resistance(excess)))),
    ])
    yield "event_liberation", deploy(resistance(3), stat("defense", own_hq, 6))
    yield "event_test_resistance2", deploy(resistance(2), draw())
    yield "event_sabotage", deploy(effect("sabotage_hand", count=3),
        play_requirement=condition("less_or_equal", left=3, right=number("count", query=enemy_hand)))
    yield "event_sortie", choose([effect("grant_mobilize", target=CHOSEN)],
        [create("event_frappe", "hand"), effect("mark_hand_seen", target=CREATED)], [board("friendly"), None])
    yield "unit_155_c_model_1917", deploy(stat("attack", SOURCE, number("multiply", left=2,
        right=number("count", query=friendly_mobilized))))
    yield "unit_48e_regiment", dict(combat={"mobilize": True, "guard_without_mobilize": True})
    yield "unit_2e_brigade", dict(**on("start_turn", when(matching(SOURCE, friendly_mobilized),
        *buff(SOURCE, 1, 1)), active_in="board"), combat={"mobilize": True})
    yield "unit_french_expedition", deploy(resistance(1))
    yield "unit_french_p_36", deploy(effect("grant_mobilize", target=CHOSEN), required=board("friendly"), optional=True)

    # Italy
    pact_key = "pact_friendly_draw"
    pact_draw = {"kind": "id", "value": memory(pact_key)}
    friendly_cost = number("total_kredit_cost", target=pact_draw)
    enemy_cost = number("total_kredit_cost", target=CREATED)
    discard_cheaper = when(condition("not", condition=equals(friendly_cost, enemy_cost)),
        when(condition("less_or_equal", left=friendly_cost, right=enemy_cost),
             effect("discard_cards", target=pact_draw), otherwise=[effect("discard_cards", target=CREATED)]))
    pact_round = when(condition("exists", target=CREATED), remember(pact_key, number("card_id", target=CREATED)),
                      effect("draw", side="enemy", count=1), when(condition("exists", target=CREATED), discard_cheaper))
    yield "event_pact_of_steel", deploy(effect("repeat", count=4, effects=[draw(), pact_round]))
    yield "unit_33rd_livorno", on("before_defend", when(condition("less_or_equal", left=2,
        right=number("attack", target=SOURCE)), effect("modify", target=SOURCE, attack=-1, defense=0)))
    yield "unit_italian_cavalry", dict(combat={"also_tank": True})
    yield "unit_obice_da_75_13", aura(all_units("friendly", alpine=True, unrevealed_covert=False), 0, mobile=True)
    yield "unit_sm_79", deploy(effect("repeat_deployment", target=CHOSEN),
        required=board("friendly", exclude_source=True, untargeted_deployment=True), optional=True)


TOW_ELITE_ORDERS = {
    "event_his_majesty_chosen": "Britain",
    "event_reich_defenders": "Germany",
    "event_soul_of_old_japan": "Japan",
    "event_heroes_of_the_soviet_union": "Soviet",
    "event_a_few_good_men": "USA",
}


def tow_recipes(catalog, static_order):
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    friendly = board("friendly", unrevealed_covert=False)
    enemy = board("enemy", unrevealed_covert=False)
    together = target("all", friendly)
    soviet = all_units("friendly", faction="Soviet", unrevealed_covert=False)

    def damage(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    for name, faction in TOW_ELITE_ORDERS.items():
        pool = [card for card in static_pool(catalog, static_order, "card_" + name, faction, KINDS - {"order"}, 99)
                if catalog[card]["rarity"] == "Unique"]
        yield name, deploy(effect("sample_cards", pool=pool, count=3,
            effects=[effect("create_selected", side="friendly", zone="hand")]))

    # Britain
    yield "event_air_power", deploy(when(equals(number("choose_one"), 0), destroy(CHOSEN), otherwise=[damage(CHOSEN, 2)]),
        choose_one_count=2, choice_targets=[board(kind="tank"), query("enemy", "board")])
    yield "event_rule_britannia", deploy(effect("for_each", query=board("friendly", faction="Britain", unrevealed_covert=False),
        effects=[stat("defense", BOUND, 2), effect("set_stat", target=BOUND, stat="attack", value=number("defense", target=BOUND))]))
    yield "unit_no1_commando", dict(combat={"lethal": True})

    # Germany
    yield "event_exploit_the_gap", deploy(when(condition("frontline_owned"),
        effect("peek_deck", count=3, units_only=True, free_with_blitz=True)))
    yield "event_pursuit", deploy(effect("retreat", target=CHOSEN), effect("temporary", target=together, operation=-1),
        required=board())
    yield "event_root_out_the_enemy", deploy(effect("modify", target=all_units(unrevealed_covert=False), attack=-1, defense=-2))
    yield "unit_361_light_regiment", on("move_to_frontline", damage(enemy_hq, 3))
    yield "unit_panzer_iii_g_desert", deploy(effect("pair_pin_protection", partner=CHOSEN),
        required=board("friendly", exclude_source=True), optional=True)
    tank_count = number("count", query=board("friendly", kind="tank", unrevealed_covert=False))
    yield "unit_wespe_desert", aura(SOURCE, number("if_less", left=0, right=tank_count, yes=1, no=0))

    # Japan
    yield "event_feigned_retreat", deploy(effect("discard_cards", target=target("all", query("friendly", "hand"))),
        effect("grant_ability", target=own_hq, key="feigned_retreat", bindings=[
            trigger("other_played_from_hand", when(subject(board("friendly")), draw()), active_in="board")]))

    # Soviet
    yield "event_conscripts", deploy(effect("create_in_deck", card="card_event_reserves", side="friendly",
        count=number("count", query=board("enemy")), shuffle=True), draw())
    yield "event_moat", deploy(*buff(CHOSEN, 5, 5), effect("operation_cost", target=CHOSEN, amount=5),
        required=board(kinds=["infantry", "tank"]))
    yield "event_tractor_factories", deploy(create("unit_t_34"), create("unit_t_34"))
    yield "event_ura", deploy(effect("temporary", target=soviet, attack=3), effect("grant_temporary_excess", target=soviet))
    yield "unit_1005th_rifles", on("before_other_played_from_hand", when(subject(query("enemy", "any", kind="order")),
        when(equals(number("card_id", target=SOURCE), number("card_id", target=CHOSEN)), draw())), active_in="board")
    yield "unit_17th_rifle_regiment", on("start_turn", heal(SOURCE), *buff(SOURCE, 1, 1), active_in="board")
    yield "unit_503rd_motors", deploy(*buff(all_units("friendly", card="card_unit_light_infantry", unrevealed_covert=False), 1, 1))

    # USA
    yield "event_direct_hit", deploy(when(equals(number("operation", target=CHOSEN), 0), destroy(CHOSEN),
        otherwise=[damage(CHOSEN, 1)]), required=board())
    yield "event_high_altitude_bombing", deploy(destroy({"kind": "sample", "query": enemy, "count": 2}))
    yield "event_patrol", deploy(effect("strip_patrol_keywords", target=CHOSEN), damage(CHOSEN, 2), required=board("enemy"))
    yield "event_special_delivery_us", deploy(effect("discard_cards", target=target("all", query("friendly", "hand", max_total_cost=2))), draw(2))
    yield "unit_164th_infantry_regiment", on("death", effect("for_targets", target=target("random", friendly), effects=buff(BOUND, 1, 1)))
    yield "unit_2_5_marines", dict(combat={"damage_bonus": [dict(kinds=GROUND + AIR, factor=2, against_frontline_only=True)]})
    yield "unit_p39_airacobra", dict(combat={"ground_combat_damage_reduction": 2})


def breakthrough_recipes(catalog, static_order):
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    friendly = board("friendly", unrevealed_covert=False)
    friendly_units = target("all", friendly)
    enemy = board("enemy", unrevealed_covert=False)
    enemy_all = target("all", query("enemy", "board", unrevealed_covert=False))
    everyone = target("all", query("any", "board", unrevealed_covert=False))
    saved = {"kind": "saved"}
    first = equals(number("choose_one"), 0)

    def damage(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    def selected_draw(count=1, **filters):
        return effect("draw_selected", query=query("friendly", "deck", **filters), count=count)

    def known_to_enemy(name):
        return [create(name, "hand"), effect("mark_hand_seen", target=CREATED)]

    def research(a, b):
        return deploy(when(first, *known_to_enemy(a), otherwise=known_to_enemy(b)), choose_one_count=2)

    def gotcha(event, test, *steps, after_play=False, stop=False):
        armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
        return dict(**on(event, when(armed, when(test,
            effect("trigger_countermeasure", target=SOURCE, stop_further_actions=stop), *steps)),
            active_in="hand", turn_side="enemy"),
            combat={"countermeasure": True, "counter_after_play": after_play})

    # Britain
    yield "event_airdrop", deploy(effect("retreat", target=CHOSEN),
        when(condition("not", condition=condition("any", query=board("enemy", "front"))),
             create("unit_2nd_parachute", "front"), create("unit_2nd_parachute", "front")),
        required=board("enemy", "front", retreatable_only=True))
    yield "unit_2nd_parachute", dict(combat={"mobilize": True})
    yield "event_fog_of_war", deploy(effect("remove", target=CHOSEN),
        effect("copy_to_owner_deck", target=CHOSEN, count=2), required=board())
    yield "event_second_chance", deploy(selected_draw(2, kind="order", countermeasure=False))
    yield "event_sea_patrol", deploy(damage(CHOSEN, 3), required=query("enemy", "board"),
        combat={"discount_friendly_air": True})
    yield "unit_avro_anson1", on("other_before_attack", when(subject(
        board("friendly", tag="subtype.spitfire")), draw()), active_in="board", turn_side="friendly")
    for name, attack in (("cruiser_mk_iii", 2), ("irish_guards", 1)):
        yield "unit_" + name, deploy(effect("pair_stat", partner=CHOSEN, stat="attack", amount=attack),
            required=board("friendly", exclude_source=True), optional=True)
    yield "unit_no_3_commando", dict(combat={"blocks_high_attack_units": True})
    yield "unit_royal_scots", dict(combat={"preferred_random_target": True})
    yield "unit_seaforth_highlanders", aura(SOURCE, number("multiply", left=3,
        right=number("active_side", side="enemy")))
    yield "unit_short_sunderland", on("end_turn", selected_draw(tag="subtype.navy", deck_order=True),
        active_in="board", turn_side="friendly")
    yield "unit_short_wellington", on("other_played_from_hand", when(
        subject(query("friendly", "any", kind="order")), effect("kredit_cost", target=SOURCE, amount=-2)),
        active_in="hand")
    yield "unit_spitfire_mk_ii", aura(SOURCE, number("if_less", left=0,
        right=number("count", query=board("friendly", adjacent_to=SOURCE, guard_only=True)),
        yes=2, no=0))

    # Germany
    yield "event_reich_research", research("event_v1_flying_bomb", "event_expanded_reich_research")
    yield "event_expanded_reich_research", research("event_synthetic_oil", "event_advanced_reich_research")
    yield "event_advanced_reich_research", research("event_type_xxi_boat", "event_uranium_club")
    yield "event_synthetic_oil", deploy(effect("schedule", turns=2, effects=[
        effect("kredits", side="friendly", amount=10), draw()]))
    yield "event_entrapment", gotcha("other_before_attack", subject(enemy), destroy(SUBJECT),
        *buff(friendly_units, 1, 1))
    yield "event_lightning_strike", gotcha("other_drawn", condition("and", conditions=[
        subject(query("enemy", "hand")), equals(number("event_amount"), 0),
    ]), damage(enemy_hq, 4))
    yield "event_sea_hunters", gotcha("other_played_from_hand", subject(enemy), destroy(SUBJECT),
        draw(), after_play=True)
    yield "event_rally", deploy(effect("for_each", query=friendly, effects=[
        effect("temporary", target=BOUND, attack=1), effect("unpin", target=BOUND)]), draw())
    yield "event_rapid_engagement", deploy(
        when(matching(CHOSEN, board("friendly", "front")), effect("remove", target=CHOSEN),
             fresh_copy(CHOSEN, "front", give_blitz=True),
             otherwise=[effect("remove", target=CHOSEN), fresh_copy(CHOSEN, "support", give_blitz=True)]),
        required=board("friendly"))
    yield "event_u_16", deploy(effect("retreat", target=CHOSEN), when(condition("any",
        query=query("friendly", "deck", tag="subtype.navy", deck_top_only=True)), draw()),
        required=board(retreatable_only=True))
    for name, stat_name, amount in (("54_jager_regiment", "operation", -1), ("stug_iii_g_schurzen", "armor", 1)):
        yield "unit_" + name, deploy(effect("pair_stat", partner=CHOSEN, stat=stat_name, amount=amount),
            required=board("friendly", exclude_source=True), optional=True)
    yield "unit_81_infanterie_regiment", dict(combat={"damage_bonus": [
        dict(kinds=["hq"], amount=3, attack_or_fight_only=True),
        dict(kinds=GROUND + AIR, amount=3, attack_or_fight_only=True, against_guard_only=True),
    ]})
    yield "unit_87_grenadier", on("countermeasure_triggered", when(
        subject(query("friendly", "discard", countermeasure=True)), *buff(SOURCE, 2, 2)),
        active_in="board", turn_side="enemy")
    yield "unit_bloom_and_voss", on("countermeasure_triggered", when(
        subject(query("friendly", "discard", countermeasure=True)), draw()),
        active_in="board", turn_side="enemy")
    yield "unit_fw_190_f", deploy(effect("return_to_hand", target=CHOSEN),
        required=board("enemy", ground_only=True), optional=True)
    yield "unit_fw_200_condor", dict(effects=[
        trigger("deploy", effect("hq_attack_rule", target=SOURCE, enabled=True)),
        trigger("start_turn", effect("hq_attack_rule", target=SOURCE, enabled=None),
                active_in="board", turn_side="friendly"),
    ])
    yield "unit_pak_40", deploy(when(matching(CHOSEN, board(kind="tank")), destroy(CHOSEN), draw(),
        otherwise=[destroy(CHOSEN)]), required=board("enemy", max_cost=2), optional=True)
    yield "unit_panzer_iii_f", dict(**deploy(*buff(all_units("friendly", kind="tank", exclude_source=True,
        unrevealed_covert=False), 1, 1)), auras=[dict(target=all_units("friendly", kind="tank",
        faction="Germany", unrevealed_covert=False), attack=0, blitz=True)])

    # Japan
    air_pool = [card for card in static_pool(catalog, static_order, "card_event_experimental_flight",
        "Japan", set(AIR), 99) if catalog[card]["rarity"] == "Unique"]
    hand = query("friendly", "hand")
    yield from weather_recipes(catalog, static_order)
    yield from breakthrough_candidate_recipes()
    yield "event_experimental_flight", deploy(effect("hand_target", query=hand, effects=[
        when(matching(saved, hand), effect("discard", target=saved),
            effect("create_random", side="friendly", zone="hand",
                   pool=reviewed_random_pool("card_event_experimental_flight", air_pool)))]))
    yield "event_sneak_attack", deploy(effect("destroy_and_purge_copies", target=CHOSEN), required=board())
    no_yamato = condition("not", condition=condition("has_ability", target=BOUND, key="yamato"))
    yamato = effect("grant_ability", target=BOUND, key="yamato", bindings=[trigger("death", damage(enemy_hq, 2))])
    yield "event_yamato", deploy(*(effect("for_each", query=board("friendly", zone,
        faction="Japan", unrevealed_covert=False), effects=[when(no_yamato, yamato)])
        for zone in ("deck", "hand", "board")))

    # Soviet
    yield "event_at_all_cost", deploy(destroy(CHOSEN), damage(everyone, 2), required=board("friendly"))
    yield "event_by_the_sword", deploy(draw(number("count", query=board("enemy"))))
    yield "event_confusion", dict(targeting=board("enemy", max_cost=3, capturable=True), effects=[
        trigger("deploy", effect("take_control", target=CHOSEN, temporary=True)),
        trigger("end_turn", effect("release_control"), active_in="discard", turn_side="friendly"),
    ])
    yield "event_minority_recruits", deploy(effect("take_control", target=CHOSEN),
        required=board("enemy", capturable=True))
    yield "event_lesser_of_two_evils", deploy(draw(2), effect("hand_target", query=hand,
        effects=[effect("discard", target=saved)]))
    yield "event_reckless_assault", deploy(effect("for_each", query=friendly, effects=[
        *buff(BOUND, 2, 2), when(condition("not", condition=condition("has_ability", target=BOUND,
            key="reckless_assault")), effect("grant_ability", target=BOUND, key="reckless_assault",
            bindings=[trigger("damage", when(condition("not", condition=subject(query("friendly", "board", kind="hq"))),
                effect("damage_as", dealer={"kind": "giver"}, target=own_hq, amount=number("event_amount"))))])),
    ]))
    yield "event_spy_ring", deploy(effect("random_branch", branches=[
        [create("event_" + name, "hand")] for name in ("royal_research", "us_military_research",
            "reich_research", "imperial_research", "soviet_military_research")]))
    yield "event_winter_offensive", deploy(damage(everyone, 4))
    yield "unit_25th_infantry_regiment", on("end_turn", when(matching(SOURCE, board("friendly", "front")),
        create("unit_light_infantry", "front"), otherwise=[create("unit_light_infantry")]),
        active_in="board", turn_side="friendly")
    yield "unit_456th_rifle_regiment", on("other_damage", when(subject(query("friendly", "board", kind="hq")),
        *buff(SOURCE, 1, 1), effect("grant_guard", target=SOURCE)), active_in="board")
    yield "unit_petlyakov_pe_2ft", on("before_other_deployment",
        effect("event_reply", value=1), active_in="board")

    # USA
    op = number("operation", target=CHOSEN)
    yield "event_bolster_the_ranks", deploy(*buff(CHOSEN, op, op),
        effect("operation_base", target=CHOSEN, value=0), required=board())
    yield "event_campaign_trail", dict(effects=[
        trigger("deploy", remember("campaign_trail_turn", number("turn")),
            effect("temporary", target=friendly_units, operation=-2)),
        trigger("other_enter_play", when(equals(memory("campaign_trail_turn"), number("turn")),
            when(subject(friendly), effect("temporary", target=SUBJECT, operation=-2))),
            active_in="discard", turn_side="friendly"),
        trigger("end_turn", when(equals(memory("campaign_trail_turn"), number("turn")), heal(friendly_units)),
            active_in="discard", turn_side="friendly"),
    ])
    yield "event_depth_charges", deploy(effect("extra_slot", side="friendly", gain=True),
        effect("grant_smokescreen", target=own_hq), effect("schedule", turns=2,
            effects=[effect("strip_protection", target=own_hq, smoke_only=True)]))
    yield "event_us_military_research", research("event_depth_charges", "event_expanded_us_research")
    yield "event_expanded_us_research", research("event_pressurized_cabin", "event_advanced_us_research")
    yield "event_advanced_us_research", deploy(when(first, *known_to_enemy("event_penicillin"), otherwise=[
        *known_to_enemy("event_manhattan_project"),
        when(condition("less_or_equal", left=number("count", query=hand), right=8),
             *known_to_enemy("event_manhattan_project")),
    ]), choose_one_count=2)
    yield "event_manhattan_project", deploy(damage(enemy_all, 6))
    yield "event_penicillin", deploy(stat("defense", friendly_units, 6), stat("defense", own_hq, 6), draw(4))
    yield "event_pressurized_cabin", deploy(destroy(target("random", enemy)), *known_to_enemy("unit_b_29_super_fortress"))
    yield "event_special_assignment", deploy(effect("hand_target", query=board("friendly", "hand"),
        effects=[effect("play_free", target=saved, zone="support")]))
    revision = number("add", left=number("revision"), right=1)
    yield "event_sniped", gotcha("other_before_attack", condition("and", conditions=[
        subject(enemy), condition("not", condition=equals(revision,
            number("memory", target=SUBJECT, key="sniped_revision"))),
    ]), effect("memory", target=SUBJECT, key="sniped_revision", value=revision),
        when(condition("not", condition=equals(number("attack", target=SUBJECT), 2)),
            effect("set_stat", target=SUBJECT, stat="attack", value=2, keep_attack_buffs=True)),
        effect("set_stat", target=SUBJECT, stat="defense", value=2, set_maximum=True))
    def allied_pool(kinds):
        eligible = {card for faction in ("USA", "Britain") for card in static_pool(
            catalog, static_order, "card_event_allied_research_effort", faction, kinds, 99)
            if catalog[card]["raw"].get("kredits", 0) >= 7}
        return [card for card in static_order if card in eligible]
    yield "event_allied_research_effort", deploy(when(first,
        effect("create_random", side="friendly", zone="hand", pool=allied_pool(KINDS - {"order"})),
        otherwise=[effect("create_random", side="friendly", zone="hand", pool=allied_pool({"order"}))]),
        choose_one_count=2)
    yield "unit_120mm_m1_gun", deploy(remember("breakthrough_damage_choice", number("choose_one")),
        choose_one_count=2, combat={"damage_bonus": [
            dict(kinds=AIR, factor=2, choice=0), dict(kinds=["tank"], factor=2, choice=1),
        ]})
    yield "unit_32nd_infantry_regiment", deploy(selected_draw(card="card_unit_32nd_infantry_regiment"))
    yield "unit_47th_infantry_regiment", dict(veteran_upgrade="card_unit_47th_infantry_regiment_vet", effects=[
        trigger("start_turn", when(condition("less_or_equal", left=13, right=number("slots", side="friendly")),
            effect("make_veteran", target=SOURCE)), active_in="board", turn_side="friendly"),
        trigger("move_to_frontline", when(equals(number("is_veteran", target=SOURCE), 1),
            effect("spawn_veteran_beside")), active_in="board"),
    ])
    yield "unit_47th_infantry_regiment_vet", {}
    yield "unit_75th_rangers", deploy(effect("operation_base", target=CHOSEN, value=0),
        required=board(), optional=True)
    yield "unit_b_17_f", dict(combat={"enemy_order_untargetable": True})
    infantry_pool = [card for card in static_pool(catalog, static_order, "card_unit_c47_skytrain",
        "USA", {"infantry"}, 1) if catalog[card]["raw"].get("kredits", 0) == 1]
    yield "unit_c47_skytrain", on("end_turn", effect("create_random", side="friendly", zone="support",
        pool=infantry_pool), active_in="board", turn_side="friendly")
    yield "unit_m10_destroyer", on("damage", when(subject(board("enemy", kind="tank")), destroy(SUBJECT)))
    yield "unit_pby_catalina", on("start_turn", draw(2), effect("hand_target", query=hand,
        effects=[effect("hand_to_deck", target=saved)]), active_in="board", turn_side="friendly")
    yield "unit_usaaf_spitfire_ix", deploy(selected_draw(air_only=True))

    # French and Italian cards registered under Breakthrough.
    def phoney_war_count(side):
        return number("maximum", left=0, right=number("subtract", left=8,
            right=number("count", query=query(side, "hand"))))

    yield "event_phoney_war", deploy(remember("opponent_draw_count", phoney_war_count("enemy")),
        draw(phoney_war_count("friendly")), effect("draw", side="enemy", count=memory("opponent_draw_count")),
        remember("opponent_draw_count", None))
    yield "unit_73e_regiment_infanterie", dict(**on("other_gained_defense", when(
        subject(query("friendly", "board", kind="hq")), *buff(SOURCE, 1, 1)), active_in="board"),
        combat={"mobilize": True})
    yield "unit_bloch_mb_150", deploy(when(equals(number("played_count", side="friendly",
        this_turn=True, units_only=True), 1), draw()))
    yield "unit_potez_63_11", on("other_enter_play", when(condition("not", condition=equals(
        number("event_method"), 5)), when(subject(board("friendly", mobilized=True)),
        stat("defense", own_hq, 2), draw())), active_in="board")

    # Further Breakthrough scripts reviewed against the native callbacks.
    partner = {"kind": "pincer_partner"}
    pincer_target = board("friendly", exclude_source=True)
    yield "unit_t_28_pincer", deploy(effect("pair_stat", partner=CHOSEN, stat="return_to_deck", amount=0),
        required=pincer_target, optional=True)
    for name, reward in (("128th_rifles", "ambush"), ("57mm_m1943", "blitz")):
        yield "unit_" + name, deploy(effect("pair_stat", partner=CHOSEN, stat=reward, amount=0),
            required=pincer_target, optional=True)
    yield "unit_222th_guard_rifles", dict(targeting=pincer_target, targeting_optional=True, effects=[
        trigger("deploy", effect("pair_stat", partner=CHOSEN, stat="link", amount=0)),
        trigger("end_turn", when(condition("exists", target=partner), heal(SOURCE), heal(partner)),
                active_in="board", turn_side="friendly"),
    ])
    survivors = effect("for_each", query=board("friendly", active_pincer=True, unrevealed_covert=False),
        effects=[when(condition("not", condition=equals(number("card_id", target=BOUND),
            number("card_id", target=SUBJECT))), *buff(BOUND, 1, 1))])
    yield "unit_5_panzergrenadier", dict(targeting=pincer_target, targeting_optional=True, effects=[
        trigger("deploy", effect("pair_stat", partner=CHOSEN, stat="link", amount=0)),
        trigger("survived_combat", when(condition("exists", target=partner), survivors),
                active_in="board", turn_side="friendly"),
        trigger("other_survived_combat", when(condition("exists", target=partner),
            when(equals(number("card_id", target=SUBJECT), number("card_id", target=partner)), survivors)),
                active_in="board", turn_side="friendly"),
    ])
    yield "unit_117th_zhytomyr", dict(combat={"ambush_attack_damage_bonus": True})
    yield "unit_35th_mountain_rifles", dict(combat={"alpine": True, "spawn_copy_on_deck_discard": True})
    yield "unit_60th_infantry_regiment", on("fully_repaired", create("unit_60th_infantry_regiment"),
        active_in="board")
    yield "unit_me_410_hornisse", on("start_turn", draw(), when(matching(CREATED, hand),
        damage(enemy_hq, number("total_kredit_cost", target=CREATED))), active_in="board", turn_side="friendly")
    yield "unit_raf_ground_crew", dict(**on("other_played_from_hand", when(
        subject(board("friendly", tag="subtype.spitfire")), *buff(SUBJECT, 1, 1)), active_in="board"),
        combat={"discounts_friendly_spitfires": True})
    yield "event_greater_purpose", deploy(effect("for_each", query=friendly, effects=[when(
        condition("not", condition=condition("has_ability", target=BOUND, key="greater_purpose")),
        effect("grant_ability", target=BOUND, key="greater_purpose", bindings=[trigger("death", draw())]))]))
    yield "event_long_range_desert_group", deploy(effect("grant_ability", target=friendly_units,
        key="lethal", bindings=[trigger("damage", when(condition("and", conditions=[
            equals(number("event_combat_damage"), 0),
            condition("less_or_equal", left=1, right=number("event_amount")),
            subject(board(min_defense_expr=1)),
        ]), destroy(SUBJECT)), active_in="board")]))
    level = number("add", left=memory("level"), right=1)
    yield "event_seize_the_initiative", dict(effects=[
        trigger("deploy", draw(level),
            effect("create", card="card_event_seize_the_initiative", side="enemy", zone="hand"),
            effect("mark_hand_seen", target=CREATED),
            effect("kredit_cost", target=CREATED, amount=level),
            effect("memory", target=CREATED, key="level", value=level)),
        trigger("reset", remember("level", None)),
    ])
    yield "event_mare_nostrum", deploy(damage(CHOSEN, number("if_less",
        left=number("defense", target=enemy_hq), right=number("defense", target=own_hq),
        yes=3, no=1)), required=board())
    yield "unit_6th_alpini_regiment", dict(combat={"alpine": True})
    yield "unit_fiat_g50", on("damage", stat("defense", own_hq, number("event_amount")))
    yield "unit_la_decima", deploy(destroy(CHOSEN), required=board("enemy", "support"), optional=True)


def breakthrough_candidate_recipes():
    friendly = board("friendly", unrevealed_covert=False)
    enemy = board("enemy", unrevealed_covert=False)
    enemy_board = query("enemy", "board", unrevealed_covert=False)
    all_friendly = target("all", friendly)
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    first = equals(number("choose_one"), 0)

    def hit(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    def seen(name):
        return [create(name, "hand"), effect("mark_hand_seen", target=CREATED)]

    def research(a, b):
        return deploy(when(first, *seen(a), otherwise=seen(b)), choose_one_count=2)

    yield "event_imperial_research", research("event_balloon_bombs", "event_expanded_imperial_rnd")
    yield "event_expanded_imperial_rnd", research("event_long_lance", "event_advanced_imperial_rnd")
    yield "event_advanced_imperial_rnd", research("event_7075_aluminium", "event_imperial_weapon_no_2")
    yield "event_balloon_bombs", deploy(effect("pin", target=target("all", enemy)))
    yield "event_long_lance", deploy(when(matching(CHOSEN, board(max_attack=3)), destroy(CHOSEN), draw(2),
        otherwise=[destroy(CHOSEN)]), required=board())
    free_zero = [fresh_copy(SOURCE), effect("kredit_cost", target=CREATED, amount=0, set=True)]
    yield "event_7075_aluminium", deploy(effect("repeat", count=3, effects=[
        create("unit_zero", "hand"), effect("kredit_cost", target=CREATED, amount=0, set=True),
        effect("grant_ability", target=CREATED, key="aluminium_zero", bindings=[trigger("death", *free_zero)]),
    ]))
    yield "event_imperial_weapon_no_2", deploy(effect("create_in_deck", card="card_unit_kikka_jet",
        side="friendly", count=4), effect("kredit_cost", target={"kind": "created_all"}, amount=0, set=True),
        effect("operation_base", target={"kind": "created_all"}, value=0))
    yield "unit_kikka_jet", on("death", effect("create_in_deck", card="card_event_kamikaze",
        side="friendly", count=4, shuffle=True))

    yield "event_soviet_military_research", research("event_aerosani", "event_expanded_soviet_research")
    yield "event_expanded_soviet_research", research("event_standard_ammo", "event_advanced_soviet_research")
    yield "event_advanced_soviet_research", deploy(when(first, *seen("event_sloped_armor"),
        otherwise=seen("event_stalin_organ") * 3), choose_one_count=2)
    yield "event_aerosani", deploy(effect("capture", target=target("all", query("enemy", "board",
        adjacent_to=CHOSEN)), effects=[hit(CHOSEN, 2), hit({"kind": "saved"}, 2)]),
        required=query("enemy", "board", any_of=[
            board("enemy", ground_only=True), query("enemy", "board", kind="hq"),
        ]))
    def ammo(zone):
        to = all_units("friendly", zone)
        return [effect("kredit_cost", target=to, amount=-1), effect("operation_cost", target=to, amount=-1)]
    yield "event_standard_ammo", deploy(*ammo("hand"), *ammo("deck"))
    yield "event_stalin_organ", deploy(effect("repeat", count=8, effects=[hit(target("random", enemy_board), 1)]))
    armor_copy = {"kind": "id", "value": memory("sloped_armor_unit")}
    yield "event_sloped_armor", dict(targeting=board("enemy"), effects=[
        trigger("deploy", create("unit_is_i"), when(condition("exists", target=CREATED),
            remember("sloped_armor_unit", number("card_id", target=CREATED)),
            effect("fight_as", dealer=CREATED, target=CHOSEN))),
        trigger("end_turn", effect("return_to_hand", target=armor_copy), remember("sloped_armor_unit", None),
                active_in="discard"),
    ])

    yield "unit_kawanishi_h8k", dict(effects=[
        trigger("deploy", forecast_prompt()),
        trigger("other_forecasted", when(subject(query("friendly", "any")), draw()), active_in="board"),
    ])
    yield "unit_kyushu_j7w3", dict(combat={"undamaged_fury": True})
    yield "unit_zero_a6m2_21", dict(combat={"double_first_enemy_play": True})
    yield "unit_1st_defense_battalion", deploy(when(condition("any",
        query=board("friendly", "front", faction="USA", unrevealed_covert=False)), stat("attack", SOURCE, 1)))
    yield "unit_4th_alabama", on("drawn", effect("mark_hand_seen", target=SOURCE),
        effect("temporary", target=all_friendly, attack=1), active_in="hand")
    yield "unit_511th_airborne", on("after_attack", when(equals(number("event_amount"), 1),
        effect("operation_cost", target=SOURCE, amount=-3)), active_in="board")
    yield "unit_red_devils", dict(combat={"enemy_target_fee": 1})
    asw_target = dict(enemy, min_defense_expr=1, registration_order=True)
    yield "event_asw_patrol", deploy(*(effect("extra_slot", side="friendly", gain=True) for _ in range(3)),
        when(condition("ally_faction", faction="USA"), destroy(target("random", asw_target))))
    yield "event_cobelligerents", deploy(effect("steal_to_deck", target=CHOSEN), required=board("enemy"))
    yield "event_screening_force", deploy(create("unit_sbd3_dauntless", give_blitz=True),
        create("unit_sbd3_dauntless", give_blitz=True), combat={"discount_friendly_definition": "card_unit_brewster_f2a"})
    yield "unit_179th_tomahawks", dict(veteran_upgrade="card_unit_179th_tomahawks_vet", effects=[
        trigger("death", when(equals(number("is_veteran", target=SOURCE), 0),
            fresh_copy(SOURCE, "support", position=0), effect("make_veteran", target=CREATED))),
        trigger("start_turn", when(equals(number("is_veteran", target=SOURCE), 1),
            destroy(target("random", enemy))), active_in="board"),
    ])
    yield "unit_179th_tomahawks_vet", {}
    yield "unit_big_red_one", dict(combat={"sets_friendly_hand_cost": 4})
    yield "unit_cameronians", on("other_played_from_hand", when(subject(query("friendly", "any", kind="order")),
        when(equals(number("played_count", side="friendly", kind="order", this_turn=True), 2), draw(2))), active_in="board")
    yield "unit_churchill_mk_iii_avre", deploy(effect("retreat",
        target=all_units("enemy", ground_only=True, unrevealed_covert=False)))
    yield "unit_m6", dict(combat={"hq_reduction_by_friendly_attack": 4})
    yield "unit_p51_b", on("death", *buff(all_friendly, 2, 2), draw(2))
    spitfires_in_hand = board("friendly", "hand", tag="subtype.spitfire")
    all_spitfires = target("all", board("friendly", "any", tag="subtype.spitfire"))
    crew_turn = "committed_crew_turn"
    crew_active = equals(memory(crew_turn), number("turn"))

    def crew_discount(to):
        return effect("sourced_kredit_cost", target=to, amount=number("multiply", left=-1,
            right=number("total_kredit_cost", target=to)))

    yield "event_committed_crew", dict(effects=[
        trigger("deploy", remember(crew_turn, number("turn")),
            effect("for_each", query=spitfires_in_hand, effects=[crew_discount(BOUND)])),
        *(trigger(hook, when(crew_active, when(subject(spitfires_in_hand), crew_discount(SUBJECT))),
            active_in="discard") for hook in ("other_reset", "other_drawn", "other_spawn_hand")),
        trigger("other_played_from_hand", when(crew_active, when(subject(board("friendly",
            tag="subtype.spitfire")), *buff(SUBJECT, 3, 3))), active_in="discard"),
        trigger("end_turn", when(crew_active, effect("sourced_kredit_cost", target=all_spitfires,
            amount=0, remove=True), remember(crew_turn, None)), active_in="discard"),
    ])
    yield "event_naval_battle", deploy(when(first,
        destroy(target("all", board(even_cost=False))),
        otherwise=[destroy(target("all", board(even_cost=True)))]), choose_one_count=2)
    yield "unit_the_professionals", on("death", effect("for_each", query=board("friendly", "deck"),
        effects=[*buff(BOUND, 2, 3), effect("give_random_combat_keyword", target=BOUND)]))


WEATHER_OMENS = {
    "sunny": "card_event_sunny1_blue_sky",
    "rain": "card_event_rain1_mist",
    "storm": "card_event_storm1_gale",
}


def forecast_prompt():
    return effect("select_card", pool=list(WEATHER_OMENS.values()), effects=[
        effect("create_selected", side="friendly", zone="hand"),
        effect("forecast_completed", target=CREATED)])


def weather_recipes(catalog, static_order):
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    own = board("friendly", unrevealed_covert=False)
    enemy = board("enemy", unrevealed_covert=False)
    anyone = board(unrevealed_covert=False)
    own_hand = query("friendly", "hand")
    enemy_hand = query("enemy", "hand")
    enemy_board = query("enemy", "board", unrevealed_covert=False)
    friendly_air = board("friendly", air_only=True, unrevealed_covert=False)
    all_enemy = target("all", enemy)
    all_friendly = target("all", own)
    direction_memory = "forecast_effect_id"
    weather_chosen = {"kind": "id", "value": memory(direction_memory)}
    active = equals(memory("weather_turn"), number("turn"))

    def repeat(count, *effects):
        return effect("repeat", count=count, effects=list(effects))

    def hit(to, amount):
        return effect("damage", target=to, amount=amount)

    def after_play(*effects, event="other_enter_play"):
        return trigger(event, when(active, *effects), active_in="discard", turn_side="friendly")

    def weather_pin(to):
        return [effect("pin", target=to),
                effect("grant_ability", target=to, key="scorching_sun_pin", bindings=[])]

    clear_pin = after_play(effect("for_each", query=own, effects=[when(
        condition("has_ability", target=BOUND, key="scorching_sun_pin", own_source=True),
        effect("unpin", target=BOUND), effect("remove_ability", target=BOUND, key="scorching_sun_pin"))]),
        event="end_turn")
    yield "event_overcast", deploy(stat("defense", own_hq, 2), stat("defense", enemy_hq, 2),
        draw(), effect("draw", side="enemy", count=1),
        effect("extra_slot", side="friendly", gain=True), effect("extra_slot", side="enemy", gain=True),
        forecast_prompt())
    for family, omen in WEATHER_OMENS.items():
        groups = [[card for card in static_order if {"subtype." + family, "subtype." + severity}
                   <= set(catalog[card]["gameplayTags"])]
                  for severity in ("lightWeather", "mediumWeather", "heavyWeather")]
        if any(len(group) != 3 for group in groups):
            raise ValueError(f"Unexpected {family} forecast candidate groups: {groups}")
        yield omen.removeprefix("card_"), dict(combat={"auto_play": True}, effects=[
            trigger("deploy", effect("select_from_groups", groups=groups, effects=[
                effect("create_selected", side="friendly", zone="discard"),
                remember(direction_memory, number("card_id", target=CREATED))])),
            trigger("start_turn", when(condition("exists", target=weather_chosen),
                fresh_copy(weather_chosen), remember(direction_memory, None)), active_in="discard"),
        ])

    yield "event_sunny2_heatwave", deploy(effect("for_each", query=anyone, effects=[
        when(matching(BOUND, board(air_only=True)), effect("temporary", target=BOUND, attack=3),
             otherwise=[effect("temporary", target=BOUND, attack=2)])]))
    yield "event_sunny2_heatwave2", deploy(effect("temporary", target=all_friendly, attack=1, operation=-1))
    yield "event_sunny2_heatwave3", dict(effects=[trigger("deploy", remember("weather_turn", number("turn"))),
        after_play(when(subject(own), effect("damage_as", dealer=SUBJECT,
            target=target("random", enemy_board), amount=number("attack", target=SUBJECT))),
            event="other_played_from_hand")])
    yield "event_sunny3_jungle_fever", dict(effects=[
        trigger("deploy", remember("weather_turn", number("turn")), effect("temporary",
                target=target("all", anyone), attack=3)),
        after_play(effect("for_each", query=own, effects=[when(equals(number("attacks_made", target=BOUND), 0),
            effect("pin", target=BOUND))]), event="end_turn"),
    ])
    yield "event_sunny3_jungle_fever2", dict(targeting=board("friendly"), effects=[
        trigger("deploy", remember("weather_turn", number("turn")), fresh_copy(CHOSEN, "support"),
                *weather_pin(CREATED)), clear_pin,
    ])
    yield "event_sunny3_jungle_fever3", dict(effects=[trigger("deploy", remember("weather_turn", number("turn"))),
        after_play(when(condition("not", condition=equals(number("event_method"), 5)),
            when(subject(own), stat("attack", SUBJECT, 2), effect("grant_blitz", target=SUBJECT))))])
    yield "event_sunny4_scorching_sun", dict(effects=[
        trigger("deploy", remember("weather_turn", number("turn")), effect("deploy_random_hand_pinned")), clear_pin,
    ])
    yield "event_sunny4_scorching_sun2", deploy(*buff(all_friendly, 3, 2))
    def free_operation(card):
        return effect("operation_cost", target=card, amount=number("multiply", left=-1,
            right=number("operation", target=card)), temporary=True)
    yield "event_sunny4_scorching_sun3", dict(effects=[
        trigger("deploy", remember("weather_turn", number("turn")),
                effect("for_each", query=friendly_air, effects=[free_operation(BOUND)])),
        after_play(when(subject(friendly_air), free_operation(SUBJECT))),
        after_play(when(subject(friendly_air), effect("damage_as", dealer=SUBJECT,
            target=enemy_hq, amount=number("attack", target=SUBJECT))), event="other_after_attack"),
    ])

    yield "event_rain2_deluge", deploy(repeat(6, stat("defense", target("random",
        query("friendly", "board", unrevealed_covert=False)), 1)))
    yield "event_rain2_deluge2", deploy(effect("modify", target=all_enemy, attack=-1, defense=0))
    yield "event_rain2_deluge3", deploy(effect("suppress", target=CHOSEN), draw(), required=board())
    yield "event_rain3_torrential_rain", deploy(effect("for_each", query=own, effects=[
        when(matching(BOUND, board(kind="infantry")), stat("defense", BOUND, 3),
             otherwise=[stat("defense", BOUND, 2)])]), stat("defense", own_hq, 3))
    yield "event_rain3_torrential_rain2", deploy(effect("pin", target=all_enemy))
    yield "event_rain3_torrential_rain3", deploy(draw(3), effect("hand_target", query=own_hand,
        effects=[effect("discard", target={"kind": "saved"})]))
    yield "event_rain4_monsoon_rain", deploy(repeat(2, effect("remove_highest_cost", side="enemy"),
        effect("remove_highest_cost", side="friendly")))
    yield "event_rain4_monsoon_rain2", deploy(effect("for_each", query=anyone, effects=[
        effect("set_stat", target=BOUND, stat="attack", value=2),
        effect("set_stat", target=BOUND, stat="defense", value=2, set_maximum=True),
        effect("operation_base", target=BOUND, value=2)]))
    infantry = all_units("friendly", kind="infantry", unrevealed_covert=False)
    yield "event_rain4_monsoon_rain3", deploy(*buff(infantry, 2, 2),
        effect("reset_operations", target=infantry))

    thunderstorm_target = target("random", query("enemy", "board", unrevealed_covert=False,
                                                 min_defense_expr=1))
    yield "event_storm2_thunderstorm", deploy(hit(thunderstorm_target, 1),
        repeat(2, effect("redirected_damage", target=thunderstorm_target, amount=1)))
    yield "event_storm2_thunderstorm2", deploy(effect("kredit_cost", target=target("random", enemy_hand), amount=1),
        effect("kredit_cost", target=target("random", own_hand), amount=-1))
    yield "event_storm2_thunderstorm3", deploy(hit(target("random", enemy), 5))
    own_storm_hand = dict(own_hand, forecast_omen=False, registration_order=True)
    enemy_storm_hand = dict(enemy_hand, forecast_omen=False, registration_order=True)
    hand_count = number("maximum", left=memory("weather_hand_count"),
                        right=number("count", query=enemy_storm_hand))
    yield "event_storm3_tropical_storm", deploy(
        remember("weather_hand_count", number("count", query=own_storm_hand)),
        effect("hand_to_deck", target=target("all", own_storm_hand)), effect("shuffle_deck", side="friendly"),
        remember("weather_hand_count", hand_count),
        effect("hand_to_deck", target=target("all", enemy_storm_hand)), effect("shuffle_deck", side="enemy"),
        draw(memory("weather_hand_count")), effect("draw", side="enemy", count=memory("weather_hand_count")),
        remember("weather_hand_count", None))
    yield "event_storm3_tropical_storm2", deploy(effect("retreat", target=target("random", enemy)),
        effect("destroy", target=target("random", enemy)))
    yield "event_storm3_tropical_storm3", deploy(hit(CHOSEN, 3), hit(target("random", enemy), 2),
        hit(target("random", enemy), 1), required=query("enemy", "board"))
    yield "event_storm4_cyclone", deploy(draw(3), hit(own_hq, number("count", query=own_hand)))
    yield "event_storm4_cyclone2", deploy(effect("capture", target=target("all", query("enemy", "board",
        adjacent_to=CHOSEN)), effects=[hit(CHOSEN, 6), hit({"kind": "saved"}, 2)]), required=board("enemy"))
    yield "event_storm4_cyclone3", deploy(effect("retreat", target=target("all", anyone)))


def read_definitions():
    definitions = {}
    for pack in ("pack-full", "training-blueprints", "training-blueprints-batch"):
        data = read_json(ROOT / f"engine/data/{pack}.json")
        definitions.update((card["id"], card) for card in data["cards"])
    return {name: d for name, d in definitions.items()
            if not {"stub", "unsupported"}.intersection(d.get("tags") or [])}


def legions_recipes(catalog):
    friendly = board("friendly", unrevealed_covert=False)
    enemy = board("enemy", unrevealed_covert=False)
    enemy_hq_query = query("enemy", "board", kind="hq")
    own_hq = target("first", own_hq_query)
    enemy_hq = target("first", enemy_hq_query)
    all_friendly = target("all", friendly)
    enemy_support = board("enemy", "support", unrevealed_covert=False)
    friendly_air = board("friendly", air_only=True, unrevealed_covert=False)
    saved = {"kind": "saved"}
    first = equals(number("choose_one"), 0)

    def hit(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    def pin(to):
        return effect("pin", target=to)

    def slot(side="friendly", gain=True):
        return effect("extra_slot", side=side, gain=gain)

    def random_draw(**filters):
        return effect("draw_selected", query=query("friendly", "deck", **filters), count=1)

    def random_buff(q, attack, defense):
        return effect("capture", target=target("random", q), effects=buff(saved, attack, defense))

    def gotcha(event, test, *steps, after_play=False):
        armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
        return on(event, when(armed, when(test,
            effect("trigger_countermeasure", target=SOURCE), *steps)), active_in="hand", turn_side="enemy") | {
                "combat": {"countermeasure": True, "counter_after_play": after_play}}

    def hq_threshold(*reward):
        active = equals(memory("legions_hq_active"), 1)
        pending = equals(memory("legions_hq_paid"), 0)
        amount = number("add", left=memory("legions_hq_damage"), right=number("event_amount"))
        return dict(effects=[
            trigger("deploy", remember("legions_hq_active", 1)),
            trigger("before_start_turn", when(active, remember("legions_hq_paid", 0),
                remember("legions_hq_damage", 0)), active_in="discard"),
            trigger("other_damage", when(active, when(pending, when(subject(enemy_hq_query),
                remember("legions_hq_damage", amount), when(condition("less_or_equal",
                    left=3, right=memory("legions_hq_damage")), remember("legions_hq_paid", 1), *reward)))),
                active_in="discard"),
        ])

    # Britain
    yield "event_against_the_odds", gotcha("other_after_attack", subject(board("any", "any")), pin(SUBJECT), draw())
    yield "event_ats", hq_threshold(draw())
    yield "event_double_strength", deploy(effect("capture",
        target=target("random", query("friendly", "hand", kind="order")), effects=[
            effect("copy_to_owner_deck", target=saved, count=1), effect("shuffle_deck", side="friendly")]))
    spitfire = board("friendly", "hand", tag="subtype.spitfire")
    yield "event_emergency_measures", deploy(effect("hand_target", query=spitfire, effects=[
        when(matching(saved, spitfire), effect("discard", target=saved), create("unit_raf_ground_crew"))]),
        play_requirement=condition("any", query=spitfire))
    yield "event_overrun", deploy(remember("combat_with_defense_turn", number("turn")))
    yield "event_resourcefulness", deploy(random_draw(tag="subtype.commando"), combat={"cipher": 1})
    yield "event_timely_supplies", deploy(draw(), effect("kredit_cost", target=CREATED, amount=-2, temporary=True))
    yield "unit_5th_parachute_brigade", dict(combat={"mobilize": True})
    yield "unit_barracuda_21", deploy(when(matching(CHOSEN, enemy), pin(CHOSEN)), hit(CHOSEN, 2),
        required=query("enemy", "board"), optional=True)
    yield "unit_beaufighter_tf_mk_x", on("before_defend", hit(SUBJECT, 3), active_in="board")
    yield "unit_intel_fusiliers", on("intel", when(subject(query("friendly", "any")),
        hit(target("random", query("enemy", "board", unrevealed_covert=False)), 3)), active_in="board")
    yield "unit_m3_grant_brit", deploy(when(condition("less_or_equal", left=21,
        right=number("defense", target=own_hq)), *buff(SOURCE, 1, 2)))

    # USA
    yield "event_fresh_recruits", gotcha("other_death", condition("and", conditions=[
        subject(board("friendly", "discard")), condition("any", query=friendly),
    ]), random_buff(friendly, 2, 3))
    yield "event_in_hour_of_need", deploy(slot(), slot())
    yield "event_island_hopping_elit", hq_threshold(random_buff(friendly, 2, 2))
    yield "event_stars_n_stripes", deploy(hit(target("all", enemy_support), number("count", query=enemy_support)))
    yield "event_united_we_stand", dict(targeting=board(), effects=[
        trigger("deploy", hit(CHOSEN, 2)),
        trigger("other_death", when(equals(number("card_id", target=INSTIGATOR),
            number("card_id", target=SOURCE)), slot(), slot("enemy")), active_in="discard"),
    ])
    friendly_gain = condition("and", conditions=[condition("event_side", side="friendly"),
        equals(number("event_amount"), 1)])
    yield "unit_1st_texas_infantry", on("extra_slot", when(friendly_gain,
        *buff(SOURCE, number("printed_attack", target=SOURCE), number("defense", target=SOURCE))), active_in="board")
    yield "unit_26th_infantry_regiment", aura(SOURCE, number("multiply", left=2, right=number("count",
        query=board(adjacent_to=SOURCE, unrevealed_covert=False))))
    yield "unit_2nd_california", dict(combat={"combat_damage_cap": 1})
    yield "unit_37mm_m1_aa_gun", on("before_attack", when(matching(SUBJECT, board()),
        effect("set_stat", target=SUBJECT, stat="attack", value=number("printed_attack", target=SUBJECT))),
        active_in="board")
    yield "unit_507th_pir", on("end_turn", stat("attack", target("random",
        board("friendly", kind="infantry", unrevealed_covert=False)), 2), active_in="board", turn_side="friendly")
    yield "unit_p_40_k", on("other_death", when(subject(board("friendly", "discard", kind="bomber")),
        destroy(target("random", enemy))), active_in="board")
    yield "unit_pb4y_2_privateer", dict(combat={"enemy_target_fee":
        catalog["card_unit_pb4y_2_privateer"]["raw"]["KreditsTax_AsEnemyTarget"]})
    yield "unit_sb2c_helldiver", on("extra_slot", when(friendly_gain, fresh_copy(SOURCE)), active_in="board")

    # Germany
    yield "event_enemy_sighted", deploy(destroy(CHOSEN), draw(), required=board(max_cost=3))
    yield "event_envelop", gotcha("other_move_to_frontline", subject(board("any", "front")),
        destroy(all_units("any", "front")))
    yield "event_gathering_storm", deploy(*(random_draw(kind=kind) for kind in (*GROUND, "fighter")))
    yield "event_lost_convoy", gotcha("other_played_from_hand", subject(enemy),
        effect("modify", target=SUBJECT, attack=-2, defense=0), after_play=True)
    gotcha_hand = query("friendly", "hand", countermeasure=True)
    yield "event_propaganda", deploy(effect("hand_target", query=gotcha_hand, effects=[
        when(matching(saved, gotcha_hand), effect("discard", target=saved), hit(enemy_hq, 3))]),
        play_requirement=condition("any", query=gotcha_hand))
    yield "event_ride_of_the_valkyries", hq_threshold(effect("kredits", side="friendly", amount=2))
    yield "event_through_the_breach", deploy(when(matching(CHOSEN, board("any", "support")),
        hit(CHOSEN, 2), otherwise=[hit(CHOSEN, 1)]), required=board())
    yield "unit_104_panzergrenadier", deploy(when(condition("any", query=board("friendly", kind="tank")),
        effect("operation_cost", target=SOURCE, amount=-1)))
    yield "unit_1097_volksgrenadier", deploy(when(condition("any", query=board("enemy", blitz=True)),
        stat("defense", SOURCE, 2), effect("grant_guard", target=SOURCE)))
    yield "unit_136_gebirgsjager", dict(combat={"alpine": True})
    yield "unit_28_jager_regiment", on("move_to_frontline",
        effect("keyword", target=SOURCE, keyword="ambush", enabled=True), active_in="board")
    yield "unit_gebirger_pionier_95", dict(**on("start_turn", effect("kredits", side="friendly", amount=1),
        active_in="board", turn_side="friendly"), combat={"alpine": True})
    yield "unit_heinkel_he_115_inv", on("before_attack", create("event_spoils_of_war", "hand"),
        effect("mark_hand_seen", target=CREATED), active_in="board")
    yield "unit_ju_88_g6", on("other_death", when(subject(board("any", "discard")), when(
        equals(number("card_id", target=INSTIGATOR), number("card_id", target=SOURCE)),
        fresh_copy(SUBJECT))), active_in="board")

    # Soviet
    light = board("friendly", "hand", card="card_unit_light_infantry")
    yield "event_deep_operation", dict(effects=[
        trigger("deploy", create("unit_light_infantry", "hand"), effect("mark_hand_seen", target=CREATED),
            create("unit_light_infantry", "hand"), effect("mark_hand_seen", target=CREATED),
            effect("grant_ability", target=target("all", light), key="deep_operation_blitz", bindings=[])),
        trigger("other_played_from_hand", when(subject(board("friendly", card="card_unit_light_infantry")),
            when(condition("has_ability", target=SUBJECT, key="deep_operation_blitz"),
                effect("grant_blitz", target=SUBJECT),
                effect("remove_ability", target=SUBJECT, key="deep_operation_blitz"))), active_in="discard"),
    ])
    yield "event_five_year_plan", deploy(draw(5), hit(own_hq, 5))
    yield "event_partisans", dict(targeting=board("enemy", capturable=True), effects=[
        trigger("deploy", effect("take_control", target=CHOSEN, temporary=True)),
        trigger("end_turn", effect("release_control", to_hand=True), active_in="discard", turn_side="friendly"),
    ])
    yield "event_promotion", deploy(effect("capture", target=target("random", board("friendly", "deck")),
        effects=[effect("draw_cards", target=saved), when(matching(saved, query("friendly", "hand")),
           effect("grant_ability", target=saved, key="promotion", bindings=[
               trigger("enter_play", *buff(SOURCE, 2, 2))]))]))
    yield "event_red_dawn", deploy(when(first, hit(CHOSEN, 3), hit(own_hq, 3),
        otherwise=[create("event_from_the_people", "hand"), effect("mark_hand_seen", target=CREATED)]),
        choose_one_count=2, choice_targets=[board(), None])
    yield "event_road_to_berlin", hq_threshold(stat("defense", own_hq, 3))
    yield "unit_125_rifle_regiment", on("other_drawn", when(subject(query("enemy", "hand")),
        hit(enemy_hq, 1)), active_in="board")
    yield "unit_152mm_howitzer_gun", on("death", hit(target("all", query("any", "board")), 1))
    yield "unit_173rd_guard_rifles", on("other_damage", when(subject(own_hq_query),
        stat("attack", SOURCE, 1)), active_in="board")
    yield "unit_175th_motorized", on("death", *(effect("kredit_cost", target=all_units("friendly", area,
        faction="Soviet", kind="tank"), amount=-1) for area in ("hand", "deck")))
    yield "unit_214th_amur", aura(all_units("friendly", tag="subtype.t34"), 0, armor=1, operation=-1)
    yield "unit_272nd_guards", on("death", create("unit_is_i"))
    yield "unit_2nd_marines_battalion", dict(combat={"incoming_combat_factor": 2})
    yield "unit_461st_rifles", on("damaged", stat("defense", own_hq, number("event_amount")), active_in="board")

    # Japan
    dawn = equals(memory("dawn_operations_turn"), number("turn"))
    def zero_operation(to):
        return effect("sourced_operation_cost", target=to, amount=number("multiply",
            left=-1, right=number("operation", target=to)))
    yield "event_dawn_operations", dict(effects=[
        trigger("deploy", remember("dawn_operations_turn", number("turn")), slot(gain=False),
            effect("for_each", query=friendly_air, effects=[zero_operation(BOUND)])),
        trigger("other_enter_play", when(dawn, when(subject(friendly_air), zero_operation(SUBJECT))),
            active_in="discard"),
        trigger("end_turn", when(dawn, effect("sourced_operation_cost", target=target("all", friendly_air),
            amount=0, remove=True), remember("dawn_operations_turn", None)), active_in="discard"),
    ])
    yield "event_new_doctrine", deploy(effect("hq_attack_rule", target=CHOSEN, enabled=False), required=board())
    yield "event_rule_the_skies", hq_threshold(*buff(target("all", friendly_air), 1, 1))
    yield "unit_ki_42_ii_ko", aura(SOURCE, number("multiply", left=number("active_side", side="friendly"),
        right=number("if_less", left=0, right=number("count", query=board("enemy", air_only=True)),
            yes=0, no=2)))
    yield "unit_nara_regiment", aura(all_friendly, 0, allow_hq_attack=True)

    # France
    yield "event_cross_of_lorraine", deploy(hit(CHOSEN, 3), required=query("enemy", "board"),
        combat={"discount_enemy_hand": True})
    yield "unit_4e_brigade", deploy(stat("attack", SOURCE,
        number("count", query=board("friendly", not_faction="France", exclude_source=True))))

    # Italy
    support_free = condition("less_or_equal", left=number("count", query=board("friendly", "support")), right=4)
    yield "event_decisive_defense", gotcha("attack_switch_target", condition("and", conditions=[
        matching(CHOSEN, own_hq_query), support_free,
    ]), create("unit_6th_alpini_regiment", position=0), effect("new_combat_defender", target=CREATED))

    # Poland
    legions = "unit_legion_pol"
    exile = board("friendly", exile=True, exclude_source=True, unrevealed_covert=False)
    known_hand = query("enemy", "hand", card_seen=True)
    enemy_advance = subject(board("enemy", "front"))
    yield "event_agency_africa", deploy(effect("capture", target=target("random", known_hand),
        effects=[fresh_copy(saved)]), combat={"cipher": 3})
    yield "event_daring_strike", deploy(hit(CHOSEN, 2), required=query("any", "board"),
        combat={"discount_friendly_exiles": 2})
    yield "event_first_to_fight", deploy(effect("grant_ability", target=CHOSEN, key="first_to_fight",
        bindings=[trigger("survived_combat", create(legions))]), required=friendly)
    yield "event_hel", deploy(stat("defense", CHOSEN, 6),
        effect("grant_ability", target=CHOSEN, key="hel_headquarters_immunity", bindings=[]),
        required=board("friendly", card="card_unit_legion_pol"))
    yield "event_orp_orzel", deploy(effect("kredit_cost", target=target("random", known_hand), amount=2),
        combat={"cipher": 1})
    yield "event_plan_west", deploy(create(legions), create(legions))
    yield "event_stretch_the_line", deploy(create(legions, position=0),
        effect("cipher", side="friendly", count=number("count",
            query=board("friendly", card="card_unit_legion_pol"))))
    stubborn = gotcha("other_before_attack", matching(CHOSEN, friendly),
        remember("stubborn_defender", number("card_id", target=CHOSEN)), stat("defense", CHOSEN, 1))
    stubborn["effects"] += [
        trigger("other_survived_combat", when(equals(memory("stubborn_defender"), number("card_id", target=SUBJECT)),
            draw(), remember("stubborn_defender", None)), active_in="discard"),
        trigger("end_turn", remember("stubborn_defender", None), active_in="discard"),
    ]
    yield "event_stubborn_defense", stubborn
    yield "event_underground_state", deploy(effect("retreat", target=CHOSEN), create(legions),
        required=enemy, combat={"cipher": 2})
    yield "event_uprising", deploy(hit(all_units(unrevealed_covert=False),
        number("destroyed_count", side="any", faction="Poland")))
    tarnow = [create(legions, position=0), draw()]
    yield "unit_16th_tarnow_regiment", dict(effects=[
        trigger("before_other_played_from_hand", when(condition("not", condition=condition("and", conditions=[
            condition("not", condition=subject(query("friendly", "any", intel=True))),
            condition("not", condition=subject(query("friendly", "any", card="card_event_stretch_the_line"))),
        ])), *tarnow), active_in="board", turn_side="friendly"),
        trigger("intel", when(subject(query("friendly", "any", countermeasure=True)), *tarnow),
            active_in="board"),
    ])
    yield "unit_37mm_bofors_gun", on("other_move_to_frontline", when(enemy_advance, hit(SUBJECT, 1)),
        active_in="board")
    yield "unit_74th_silesian_regiment", on("other_move_to_frontline", when(enemy_advance, pin(SUBJECT)),
        active_in="board")
    yield "unit_7tp", on("other_survived_combat", when(subject(friendly), when(condition("not",
        condition=equals(memory("7tp_trigger_turn"), number("turn"))), remember("7tp_trigger_turn", number("turn")),
        draw())), active_in="board")
    yield "unit_fairey_battle_elit", on("other_played_from_hand", when(subject(exile), *buff(SUBJECT, 1, 1)),
        active_in="board")
    yield "unit_polish_hurricane", deploy(*buff(CHOSEN, 1, 1), effect("operation_cost", target=CHOSEN, amount=-1),
        required=exile, optional=True)
    yield "unit_polish_sherman", dict(combat={"free_operations_after_exile": True})
    yield "unit_pzl_11", dict(combat={"discounts_friendly_exiles": True})
    yield "unit_pzl_7", on("other_move_to_frontline", when(enemy_advance, effect("retreat", target=SOURCE)),
        active_in="board")
    yield "unit_spitfire_mk_v_pol", deploy(*buff(CHOSEN, 1, 1), effect("grant_guard", target=CHOSEN),
        required=board("friendly", ground_only=True), optional=True)
    yield "unit_sturmovik_pol", on("other_survived_combat", when(subject(
        board("friendly", min_armor=1)), *buff(SUBJECT, 1, 1)), active_in="board")
    yield "unit_legion_pol", on("intel", when(subject(query("friendly", "any")), *buff(SOURCE, 1, 1)),
        active_in="board")


def world_at_war_recipes(catalog, static_order):
    own_hq_query = query("friendly", "board", kind="hq")
    enemy_hq_query = query("enemy", "board", kind="hq")
    own_hq = target("first", own_hq_query)
    enemy_hq = target("first", enemy_hq_query)
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    enemy_board = query("enemy", "board", unrevealed_covert=False)
    friend_units = target("all", friends)
    other_friends = board("friendly", exclude_source=True, unrevealed_covert=False)
    saved = {"kind": "saved"}

    def hit(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    def exists(to):
        return condition("exists", target=to)

    def has(q):
        return condition("any", query=q)

    def sum_stat(q, stat_name):
        key = "deployment_stat_total"
        return [remember(key, 0), effect("for_each", query=q, effects=[
            remember(key, number("add", left=memory(key), right=number(stat_name, target=BOUND)))])]

    def counter(event, test, *steps):
        armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
        return on(event, when(armed, when(test, effect("trigger_countermeasure", target=SOURCE), *steps)),
                  active_in="hand", turn_side="enemy") | {"combat": {"countermeasure": True}}

    # Britain
    expensive_hand = query("friendly", "hand", min_total_cost=5)
    yield "event_observer_corps", deploy(effect("hand_target", query=expensive_hand, effects=[
        when(matching(saved, expensive_hand), effect("sourced_kredit_cost", target=saved, amount=-2))]))
    friendly_air = board("friendly", air_only=True, unrevealed_covert=False)
    yield "event_pound", deploy(*sum_stat(friendly_air, "attack"),
        hit(CHOSEN, memory("deployment_stat_total")), required=board(ground_only=True))
    shortage = "supply_shortage"
    yield "event_supply_shortage", dict(effects=[
        trigger("deploy", effect("grant_ability", target=target("all", foes), key=shortage, bindings=[])),
        trigger("start_turn", hit(target("all", board(original_side_active=True, unrevealed_covert=False,
            has_granted_ability=shortage)), 1), active_in="discard", turn_side="any"),
    ])
    yield "unit_2nd_para_c", deploy(effect("pair_stat", partner=CHOSEN, stat="lethal", amount=0),
        required=board("friendly", exclude_source=True), optional=True)
    yield "unit_1st_london_brigade", aura(all_units("friendly", faction="Britain",
        ground_only=True, exclude_source=True, unrevealed_covert=False), 2)
    yield "unit_oxford", on("other_enter_play", when(condition("not", condition=equals(number("event_method"), 5)),
        when(subject(board("friendly", guard_only=True, unrevealed_covert=False)), *buff(SUBJECT, 1, 3))),
        active_in="board")
    yield "unit_spitfire_mk_iia", deploy(when(has(board("enemy", air_only=True, unrevealed_covert=False)),
        *buff(SOURCE, 2, 2), otherwise=[effect("keyword", target=SOURCE, keyword="fury", enabled=True)]))
    yield "unit_tiger_moth", deploy(stat("defense", CHOSEN, 1), when(exists(CHOSEN),
        effect("modify", target=CHOSEN, attack=number("subtract",
            left=number("defense", target=CHOSEN), right=number("printed_attack", target=CHOSEN)),
            defense=0)), required=board("friendly"), optional=True)
    whirlwind = when(equals(number("card_id", target=CHOSEN), number("card_id", target=SOURCE)),
        hit(enemy_hq, 3))
    yield "unit_whirlwind", dict(effects=[
        trigger(event, when(subject(query("enemy", "any")), when(exists(CHOSEN), whirlwind)), active_in="board")
        for event in ("other_before_attack", "before_other_played_from_hand")
    ])

    # France
    yield "event_chasing_shadows", deploy(effect("advance_units", target=CHOSEN, forced=True),
        required=board("any", "support", can_advance=True))
    yield "unit_43e_regiment_motorise", dict(combat={"mobilize": True}, effects=[
        trigger("lose_mobilize", heal(friend_units), active_in="board")],
        suppression_exceptions=["lose_mobilize"])
    yield "unit_1er_marins_commandos", dict(combat={"mobilize": True}, effects=[
        trigger("other_gained_defense", when(subject(own_hq_query), hit(target("random", enemy_board), 1)),
            active_in="board"),
    ])
    yield "unit_2e_rima", on("end_turn", effect("grant_mobilize", target=all_units(
        adjacent_to=SOURCE, unrevealed_covert=False)), active_in="board", turn_side="friendly")
    yield "unit_farman_222", on("damage", when(subject(enemy_hq_query), draw()), active_in="board")

    # Germany
    yield "event_bypass", deploy(*sum_stat(board("friendly", "front", faction="Germany",
        kind="tank", unrevealed_covert=False), "kredit_cost"),
        hit(CHOSEN, memory("deployment_stat_total")), required=query("any", "board", kind="hq"))
    yield "event_case_yellow", deploy(hit(CHOSEN, 1), stat("attack", friend_units, 1),
        effect("discard_random", side="enemy", count=1), required=query("any", "board", unrevealed_covert=False))
    eligible = {name for faction in (*FACTIONS, "France", "Italy", "Poland", "Neutral")
        for name in static_pool(catalog, static_order, "card_event_harass", faction, KINDS - {"order"}, 99)}
    harass_pool = [name for name in static_order if name in eligible]
    yield "event_harass", deploy(effect("return_to_hand", target=CHOSEN),
        when(has(friendly_air), effect("convert_random_same_cost", target=CHOSEN, pool=harass_pool)),
        required=board())
    yield "event_scatter_tactics", counter("other_before_attack", subject(foes),
        effect("temporary", target=target("all", foes), attack=-2))
    eagle = "eagle_day_unit"
    eagle_air = board("friendly", "hand", faction="Germany", air_only=True)
    eagle_unit = {"kind": "id", "value": memory(eagle)}
    yield "event_eagle_day", dict(effects=[
        trigger("deploy", effect("hand_target", query=eagle_air, effects=[
            when(matching(saved, eagle_air), effect("deploy_from_hand_free", target=saved),
                when(matching(saved, friends), effect("grant_blitz", target=saved),
                    remember(eagle, number("card_id", target=saved))))])),
        trigger("end_turn", effect("return_to_hand", target=eagle_unit), remember(eagle, None),
            active_in="discard", turn_side="friendly"),
    ])
    yield "unit_fieseler_156", on("end_turn", effect("activate_countermeasure",
        target=target("random", query("friendly", "hand", inactive_countermeasure=True))),
        active_in="board", turn_side="friendly")
    yield "unit_heinkel_he_111_waw", on("after_attack", hit(enemy_hq,
        number("distinct_kinds", side="friendly", include_tanks=True)), active_in="board")
    tiger_bonus = effect("kredits", side="friendly", amount=number("multiply", left=2,
        right=number("count", query=board("friendly", faction="Germany", unrevealed_covert=False))))
    yield "unit_king_tiger_ii", dict(effects=[
        trigger(event, tiger_bonus, active_in="board") for event in ("deploy", "after_attack", "move_to_frontline")
    ])
    salamander = "world_at_war_salamander_removed"
    yield "unit_salamander", dict(effects=[
        *(trigger(event, remember(salamander, 1), effect("remove", target=SOURCE), active_in="board")
          for event in ("after_attack", "attack_stopped")),
        trigger("start_turn", when(equals(memory(salamander), 1), create("unit_salamander"),
            remember(salamander, None)), active_in="discard", turn_side="friendly"),
    ])

    # Italy
    hq_gap = number("subtract", left=number("defense", target=own_hq), right=number("defense", target=enemy_hq))
    yield "unit_76th_napoli", deploy(stat("attack", SOURCE, number("maximum", left=0, right=hq_gap)))
    yield "unit_7th_alpini", dict(combat={"alpine": True}, effects=[
        trigger("damage", stat("defense", own_hq, number("event_amount")), active_in="board")])

    # Japan
    yield "unit_114th_infantry_regiment", on("destruction_triggered", when(subject(board("friendly", "any")),
        when(condition("not", condition=equals(number("triggered_again"), 1)),
            when(condition("not", condition=condition("and", conditions=[
                condition("not", condition=matching(SOURCE, friends)),
                condition("not", condition=equals(number("self_also_destroyed"), 1)),
            ])), effect("event_reply", value=1)))), active_in="any")
    top_air = target("first", board("friendly", "deck", air_only=True, deck_order=True))
    yield "event_flight_to_oblivion", deploy(effect("capture", target=top_air, effects=[
        when(exists(saved), effect("discard_cards", target=saved),
            effect("repeat", count=number("printed_attack", target=saved),
                effects=[hit(target("random", enemy_board), 1)])),
    ]))

    # Poland
    frontline = all_units("any", "front", unrevealed_covert=False)
    yield "event_hold_the_line", counter("other_move_to_frontline",
        subject(board("enemy", "front")), effect("pin", target=frontline), hit(frontline, 1))
    hand_space = condition("less_or_equal", left=number("count", query=query("friendly", "hand")), right=8)
    opposing_orders = query("enemy", "deck", kind="order", countermeasure=False, deck_order=True)
    yield "event_orp_blyskawica", deploy(when(hand_space, effect("capture",
        target=target("random", opposing_orders), effects=[
            when(exists(saved), fresh_copy(saved), when(exists(CREATED), stat("defense", own_hq,
                number("kredit_cost", target=CREATED)))),
        ])), combat={"cipher": 2})
    yield "event_lysander_pl", dict(combat={"cipher": 2}, effects=[
        trigger(event, when(subject(query("enemy", "any", card_seen=True, countermeasure=gotcha)),
            hit(enemy_hq, 1)), active_in="board")
        for event, gotcha in (("before_other_played_from_hand", False), ("countermeasure_triggered", True))
    ])
    exile_pool = [name for name in static_order if (card := catalog[name])["faction"] == "Poland"
        and card["raw"].get("exileNation") and card["cardSet"] in ACTIVE_CARD_SETS
        and (catalog["card_unit_p37los"]["raw"].get("isReserved") or not card["raw"].get("isReserved"))]
    yield "unit_p37los", on("other_death", when(subject(board("friendly", "discard", faction="Poland",
        air_only=True)), effect("create_random", side="friendly", zone="hand", pool=exile_pool)), active_in="board")

    yield "unit_1st_grenadier_regiment", on("other_damage", when(
        matching(INSTIGATOR, board("enemy", "any")), when(
            condition("not", condition=equals(number("card_id", target=SUBJECT), number("card_id", target=SOURCE))),
            destroy(INSTIGATOR))), active_in="board")
    yield "unit_2nd_infantry_regiment", deploy(
        *(when(matching(CHOSEN, board(**{keyword: True})),
                effect("keyword", target=SOURCE, keyword=keyword, enabled=True))
          for keyword in ("ambush", "blitz", "fury")),
        when(matching(CHOSEN, board(guard_only=True)), effect("grant_guard", target=SOURCE)),
        when(matching(CHOSEN, board(min_armor=1)), when(
            condition("not", condition=matching(SOURCE, board(min_armor=1))), effect("grant_armor", target=SOURCE, amount=1))),
        when(matching(CHOSEN, board(shock=True)), effect("grant_shock", target=SOURCE)),
        when(matching(CHOSEN, board(smokescreen=True)), effect("grant_smokescreen", target=SOURCE)),
        required=board(), optional=True)
    yield "unit_sherman_firefly_pl", on("other_before_attack", when(matching(CHOSEN, friends),
        *buff(CHOSEN, 1, 1)), active_in="board")
    yield "unit_yak_9_pl", aura(all_units("friendly", exile=True, unrevealed_covert=False), 0, blitz=True)

    # Soviet
    reinforcements = "world_at_war_reinforcements"
    yield "event_hasty_reinforcements", dict(effects=[
        trigger("deploy", remember(reinforcements, number("turn"))),
        trigger("other_enter_play", when(equals(memory(reinforcements), number("turn")),
            when(subject(friends), when(condition("not", condition=equals(number("event_method"), 5)),
                effect("roll_reinforcement", target=SUBJECT)))), active_in="discard"),
    ])
    yield "event_machines_of_war", deploy(effect("recruit_deck_infantry"))
    yield "event_monastyr", deploy(destroy(all_units(max_combat_keywords=1, unrevealed_covert=False)))
    yield "unit_60th_cavalry_regiment", dict(combat={"limits_orders_per_turn": True})
    yield "unit_bryansk_irregulars", dict(effects=[
        trigger("damaged", when(subject(board("any", "any")), effect("record_damage_dealer")), active_in="board"),
        trigger("before_start_turn", effect("record_damage_dealer", reset=True), active_in="board", turn_side="any"),
        trigger("other_reset", effect("record_damage_dealer", remove=True), active_in="board"),
        trigger("death", effect("damage_recorded_dealers", amount=3)),
    ])
    yield "unit_ilyushin_10", on("death", effect("copy_last_destroyed_ground_unit"))
    yield "event_out_with_the_old", deploy(effect("trigger_destruction", target=CHOSEN),
        effect("convert", target=CHOSEN, card="card_unit_yak_9"),
        required=board("friendly", faction="Soviet", air_only=True, damaged_only=True))
    yield "event_surazh_gate", deploy(effect("pin", target=CHOSEN),
        hit(all_units(adjacent_to=CHOSEN, unrevealed_covert=False), 2), required=board())
    yield "unit_39th_rifle_regiment", deploy(effect("take_control", target=CHOSEN),
        required=board("enemy", max_cost=2, capturable=True), optional=True)
    yield "unit_p_39_airacobra", deploy(destroy(target("random", other_friends)))

    # USA
    firewall = "world_at_war_firewall"
    yield "event_firewall", dict(targeting=board(), effects=[
        trigger("deploy", remember(firewall, number("card_id", target=CHOSEN)),
            effect("hq_attack_rule", target=CHOSEN, enabled=True)),
        trigger("other_suppressed", when(equals(memory(firewall), number("card_id", target=SUBJECT)),
            effect("hq_attack_rule", target=SUBJECT, enabled=None), remember(firewall, None)), active_in="discard"),
    ])
    yield "unit_112th_infantry_regiment", aura(SOURCE, number("multiply", left=2,
        right=number("count", query=board(adjacent_to=SOURCE, unrevealed_covert=False))))
    yield "unit_442nd_infantry_regiment", on("death", when(equals(number("active_side", side="enemy"), 1),
        fresh_copy(SOURCE), effect("mark_hand_seen", target=CREATED)))
    yield "unit_5th_medical_battalion", dict(**aura(target("all", other_friends), 1), effects=[
        trigger("end_turn", heal(target("all", other_friends)), active_in="board", turn_side="friendly"),
    ])
    yield "unit_5th_rangers", deploy(when(equals(number("choose_one"), 0),
        effect("operation_base", target=SOURCE, value=0), otherwise=buff(SOURCE, 4, 4)), choose_one_count=2)
    yield "unit_m4a2", deploy(create("unit_m4a2"))
    yield "unit_p47d_25_waw", deploy(destroy(target("random", board("enemy", "front", unrevealed_covert=False))))
    yield "unit_seagull", dict(combat={"hq_damage_cap_per_turn": 4})
    yield "unit_seahawk", dict(combat={"enemy_damage_reduction": 1})
    yield "unit_tigercat", on("end_turn", create("unit_sbd3_dauntless"), active_in="board", turn_side="friendly")


def world_at_war_review_notes(report, catalog, static_order, available):
    missing_rules = {
        "event_supply_shortage": "Track the unit's original side and apply simultaneous damage to all surviving granted targets.",
        "unit_heinkel_he_111_waw": "Count native unit types, including tanks; the existing non-tank count serves different cards.",
        "event_hasty_reinforcements": "Reroll already-present keywords in the native sequence while preserving the random stream.",
        "event_machines_of_war": "Preserve the native card enumeration, gold state, and discard behavior when the support line is full.",
        "unit_2nd_para_c": "Pincer must grant and revoke combat-only lethal on both partners.",
        "event_chasing_shadows": "Validate the selected side's available frontline slots, then move a pinned target if the native forced move allows it.",
        "unit_43e_regiment_motorise": "Dispatch loss of Mobilize, including suppression and damage, before healing allies.",
        "event_eagle_day": "Direct play from hand needs native payment, Blitz, deployment and turn-end return of the exact instance.",
        "unit_fieseler_156": "Activate a randomly selected inactive Countermeasure through native direct play, including its activation callbacks.",
        "unit_114th_infantry_regiment": "Repeat another friendly Destruction at the native callback stage without recursive amplification.",
        "event_monastyr": "Count the native effective combat keywords, including temporary grants and suppression.",
        "unit_60th_cavalry_regiment": "Track the one-order allowance on both sides, including a Cavalry unit entering after an order.",
        "unit_bryansk_irregulars": "Persist the ordered list of attackers this turn, pruning resets and units that leave play.",
        "unit_ilyushin_10": "Select the last friendly ground unit destroyed this battle using its original identity and native history order.",
        "unit_seagull": "Apply a per-turn HQ damage cap across combat and orders at the correct damage stages.",
        "unit_seahawk": "Apply the enemy damage penalty at the corresponding combat and non-combat damage stages.",
    }
    for short, reason in missing_rules.items():
        row = report["card_" + short]
        if row["status"] == "needs review":
            row.update(status="missing engine rule", reason=reason)
    p37 = report["card_unit_p37los"]
    if p37["status"] == "missing generated cards":
        p37.update(status="missing random pool definitions",
            reason="Requires the complete native Polish Exile pool in static order.")
    harass = "card_event_harass"
    pool = {candidate for faction in (*FACTIONS, "France", "Italy", "Poland", "Neutral")
            for candidate in static_pool(catalog, static_order, harass, faction, KINDS - {"order"}, 99)}
    if report[harass]["status"] == "missing generated cards":
        report[harass].update(status="missing random pool definitions", pool_size=len(pool),
            cards=[candidate for candidate in static_order if candidate in pool and candidate not in available],
            reason="Uses the full native static pool, then filters by the returned unit's cost.")


def brothers_in_arms_recipes(catalog, static_order):
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    enemy_board = query("enemy", "board", unrevealed_covert=False)
    own_hq_query = query("friendly", "board", kind="hq")
    own_hq = target("first", own_hq_query)
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    first = equals(number("choose_one"), 0)
    saved = {"kind": "saved"}

    def hit(to, amount):
        return effect("damage", target=to, amount=amount)

    def destroy(to):
        return effect("destroy", target=to)

    def at_least(n, value):
        return condition("less_or_equal", left=n, right=value)

    def present(q):
        return condition("any", query=q)

    def not_(test):
        return condition("not", condition=test)

    def veteran(to=SOURCE):
        return equals(number("is_veteran", target=to), 1)

    def promote(to=SOURCE):
        return effect("make_veteran", target=to)

    def veteran_bindings(unit, *bindings, **extra):
        return dict(veteran_upgrade="card_" + unit + "_vet", effects=list(bindings), **extra)

    def repeated(count, *steps):
        return effect("repeat", count=count, effects=list(steps))

    def retreat(to):
        return effect("retreat", target=to)

    def front_free(side):
        return not_(present(board(side, "front")))

    def static_units(source, faction, kinds):
        return static_pool(catalog, static_order, "card_" + source, faction, kinds, 99)

    # Britain
    yield "event_desert_raid", dict(effects=[
        trigger("deploy", remember("desert_raid_active", 1)),
        trigger("before_start_turn", remember("desert_raid_active", None), active_in="discard",
            turn_side="friendly"),
    ])
    def escort_reward(name):
        return effect("create_in_deck", card="card_event_" + name + "_eg", side="friendly", count=1,
            shuffle=True)

    yield "event_escort_group", deploy(when(first, escort_reward("materials"),
        otherwise=[escort_reward("armaments")]), choose_one_count=2)
    deck_age = "escort_group_turns"
    ageing = trigger("end_turn", remember(deck_age, number("add", left=memory(deck_age), right=1)),
        active_in="deck", turn_side="friendly")
    yield "event_materials_eg", dict(effects=[ageing,
        trigger("reset", remember(deck_age, None)),
        trigger("deploy", when(at_least(4, memory(deck_age)), draw(8), otherwise=[draw(4)]))])
    yield "event_armaments_eg", dict(targeting=query("any", "board"), effects=[ageing,
        trigger("reset", remember(deck_age, None)),
        trigger("deploy", when(at_least(4, memory(deck_age)), hit(CHOSEN, 8), otherwise=[hit(CHOSEN, 4)]))])
    yield "event_hms_hermes", deploy(repeated(5, create("unit_swordfish")))
    elite = [name for name in static_units("event_partnership", "USA", KINDS - {"order"})
             if catalog[name]["rarity"] == "Unique"]
    yield "event_partnership", deploy(effect("create_random", side="friendly", zone="support", pool=elite))
    spitfire = board(tag="subtype.spitfire")
    yield "event_refit_bia", deploy(when(first, effect("draw_selected", count=1,
        query=board("friendly", "deck", tag="subtype.spitfire")),
        otherwise=[effect("grant_blitz", target=CHOSEN)]), choose_one_count=2, choice_targets=[None, spitfire])
    bond_pool = [name for name in static_units("event_strong_bond", "USA", KINDS - {"order"})
                 if catalog[name]["raw"].get("kredits", 0) == 3]
    yield "event_strong_bond", deploy(effect("grant_guard", target=CHOSEN),
        effect("grant_ability", target=CHOSEN, key="strong_bond", bindings=[
            trigger("start_turn", effect("create_random", side="friendly", zone="support", pool=bond_pool),
                active_in="board", turn_side="friendly"),
        ]), required=board("friendly", ground_only=True))
    yield "unit_6th_airlanding_brigade", dict(combat={"boost_friendly_single_combat_damage": True})
    yield "unit_blenheim_mk_i", dict(combat={"double_damage_with_empty_frontline": True})
    unit = "unit_hurricane_mk_ii_c_trop"
    yield unit, veteran_bindings(unit, trigger("survived_combat", promote()))
    yield unit + "_vet", {}
    yield "unit_vildebeest", dict(effects=[
        trigger(event, when(equals(number("event_combat_damage"), 1),
            when(equals(number("event_amount"), 1), when(matching(INSTIGATOR, board("friendly", "any")),
                hit(enemy_hq, 2)))), active_in="board")
        for event in ("damage", "other_damage")
    ])

    # France
    yield "event_ambush", deploy(hit(CHOSEN, 3),
        when(not_(present(foes)), hit(enemy_hq, 3)), required=board())
    yield "event_plan_d", deploy(when(first, effect("temporary", target=target("all", friends), attack=2),
        otherwise=[stat("defense", target("all", friends), 2)]), choose_one_count=2)
    yield "unit_1e_bfl", deploy(hit(enemy_hq, number("count", query=board("friendly", not_faction="France",
        unrevealed_covert=False))))
    yield "unit_31e_algiers", aura(all_units(adjacent_to=SOURCE, not_faction="France", unrevealed_covert=False), 2)

    # Germany
    yield "event_maelstrom", deploy(hit(all_units(veteran=False, unrevealed_covert=False), 4))
    yield "event_momentum", deploy(when(front_free("enemy"),
        create("unit_panzer_i_brothers", "front"), create("unit_panzer_i_brothers", "front")))
    pocket = "protect_pocket_turn"
    yield "event_protect_the_pocket", dict(effects=[
        trigger("deploy", draw(4), when(at_least(4, number("count", query=board("friendly", active_pincer=True))),
            remember(pocket, number("add", left=number("turn"), right=1)))),
        trigger("start_turn", when(equals(memory(pocket), number("turn")),
            effect("force_end_turn"), remember(pocket, None)), active_in="discard", turn_side="enemy"),
    ])
    yield "event_rout", deploy(effect("convert", target=CHOSEN, card="card_unit_routed_troops"),
        required=board(max_cost=2))
    yield "unit_routed_troops", {}
    yield "unit_list_regiment", deploy(when(present(board("friendly", "front")), retreat(CHOSEN)),
        required=board("enemy"), optional=True)
    yield "unit_me_bf_110_brothers", deploy(when(present(board("friendly", "front")),
        effect("grant_blitz", target=SOURCE)))
    for unit, partner, reward in (
        ("unit_119_grenadier", "card_unit_35_grenadier", [
            effect("modify", target=target("all", foes), attack=-1, defense=-2)]),
        ("unit_35_grenadier", "card_unit_119_grenadier", [hit(enemy_hq, 4)]),
    ):
        requirement = present(board("friendly", card=partner))
        yield unit, veteran_bindings(unit,
            trigger("enter_play", when(requirement, promote()), active_in="board"),
            trigger("other_enter_play", when(requirement, promote()), active_in="board"),
            trigger("end_turn", when(veteran(), *reward), active_in="board", turn_side="friendly"))
        yield unit + "_vet", {}
    unit = "unit_50_infantry_regiment"
    yield unit, veteran_bindings(unit, trigger("move_to_frontline", promote(), active_in="board"))
    yield unit + "_vet", {}
    unit = "unit_panzer_i_brothers"
    yield unit, veteran_bindings(unit, trigger("damage", when(matching(SUBJECT,
        query("enemy", "board", kind="hq")), promote()), active_in="board"),
        trigger("becoming_veteran", create(unit, "hand"), effect("mark_hand_seen", target=CREATED)))
    yield unit + "_vet", {}
    unit = "unit_7_schutzen"
    yield unit, veteran_bindings(unit, trigger("other_death", when(equals(number("card_id", target=INSTIGATOR),
        number("card_id", target=SOURCE)), when(equals(number("event_combat_damage"), 1),
            when(equals(number("active_side", side="friendly"), 1), promote()))), active_in="board"),
        trigger("becoming_veteran", hit(enemy_hq, 3)))
    yield unit + "_vet", {}

    unit = "unit_stuka_brothers"
    yield unit, veteran_bindings(unit,
        trigger("before_other_death", when(veteran(), when(equals(number("active_side", side="friendly"), 1),
            when(equals(number("event_combat_damage"), 1), when(subject(board("enemy", ground_only=True)),
                effect("discard_random", side="enemy", count=1))))), active_in="board"),
        trigger("other_death", when(subject(board("enemy", "discard", ground_only=True)), promote()),
            active_in="board"))
    yield unit + "_vet", {}

    # Italy
    count_gap = number("maximum", left=0, right=number("subtract",
        left=number("count", query=friends), right=number("count", query=foes)))
    yield "event_brute_force", deploy(hit(CHOSEN, count_gap), required=enemy_board)
    yield "event_naval_engagement", deploy(heal(all_units("friendly", "support", unrevealed_covert=False)),
        destroy(all_units("enemy", "support", unrevealed_covert=False)))
    yield "unit_80th_pasubio", on("damage", stat("defense", own_hq, number("event_amount")), active_in="board")
    yield "unit_fiat_cr_32", on("other_gained_defense", when(subject(own_hq_query),
        heal(target("random", friends))), active_in="board")
    yield "unit_macchi_c205", dict(combat={"damage_bonus": [{"kinds": AIR, "amount": 2}]})

    # Japan
    attachments = number("played_count", side="friendly", definition="card_event_diplomatic_attache")
    yield "event_diplomatic_attache", deploy(hit(CHOSEN, attachments), required=enemy_board)
    shinano_first_hit = "shinano_first_hit"
    living_units = query("any", "board", units_only=True, min_defense_expr=1)
    shinano_targets = target("random", query("enemy", "board", unrevealed_covert=False,
                                             min_defense_expr=1))
    yield "event_shinano", deploy(remember(shinano_first_hit, 1),
        repeated(number("count", query=living_units),
            when(equals(memory(shinano_first_hit), 1),
                hit(shinano_targets, 1), remember(shinano_first_hit, 0),
                otherwise=[effect("redirected_damage", target=shinano_targets, amount=1)])),
        remember(shinano_first_hit, None))
    yield "event_japan_duty", deploy(effect("grant_ability", target=target("all", friends),
        key="japan_duty", bindings=[trigger("destruction_triggered", when(equals(
            number("card_id", target=SOURCE), number("card_id", target=SUBJECT)), effect("event_reply", value=1)))]))
    yield "event_jungle_warfare", deploy(effect("grant_ability", target=CHOSEN, key="jungle_warfare",
        bindings=[trigger("death", hit(target("random", enemy_board), 2))]),
        effect("trigger_destruction", target=CHOSEN), required=board())
    horizon_key = "on_the_horizon_turn"
    horizon_units = all_units("friendly", "any", has_granted_ability="on_the_horizon")
    yield "event_on_the_horizon", dict(effects=[
        trigger("deploy", remember(horizon_key, number("turn")),
            effect("grant_ability", target=target("all", friends), key="on_the_horizon", bindings=[]),
            effect("temporary", target=target("all", friends), immune=True),
            effect("hq_attack_rule", target=target("all", friends), enabled=True)),
        trigger("end_turn", when(equals(memory(horizon_key), number("turn")),
            effect("hq_attack_rule", target=horizon_units, enabled=None),
            effect("remove_ability", target=horizon_units, key="on_the_horizon"), remember(horizon_key, None)),
            active_in="discard", turn_side="friendly"),
    ])
    mission = "stealth_mission_unit"
    mission_target = {"kind": "id", "value": memory(mission)}
    yield "event_stealth_mission", dict(targeting=friends, effects=[
        trigger("deploy", remember(mission, number("card_id", target=CHOSEN)),
            effect("grant_ability", target=CHOSEN, key="stealth_mission", bindings=[])),
        trigger("start_turn", when(matching(mission_target, friends), when(condition("has_ability",
            target=mission_target, key="stealth_mission", own_source=True),
            effect("remove", target=mission_target), effect("kredits", side="friendly", amount=6), draw(3))),
            remember(mission, None), active_in="discard", turn_side="friendly"),
    ])
    yield "unit_66th_independent", deploy(destroy(CHOSEN),
        required=board("enemy", min_adjacent_units=2), optional=True)
    unit = "unit_ki_45_dragon_slayer"
    yield unit, veteran_bindings(unit, trigger("deploy", when(equals(
        number("played_count", side="friendly", definition="card_unit_ki_45_dragon_slayer"), 1), promote())))
    yield unit + "_vet", {}
    yield "unit_matsumoto_regiment", on("destruction_triggered", hit(enemy_hq, 1), active_in="board")
    yield "unit_okayama_regiment", dict(combat={"blocks_unit_repairs": True})
    yield "unit_kokuras_sword", on("death", effect("pass_destruction",
        pool=reviewed_random_pool("card_unit_kokuras_sword",
                                  static_units("unit_kokuras_sword", "Japan", set(GROUND)))))

    # Poland
    yield "event_act_on_the_intel", deploy(hit(CHOSEN, number("count",
        query=query("enemy", "hand", card_seen=True))), required=enemy_board, combat={"cipher": 3})
    yield "event_rapid_response", deploy(repeated(number("count", query=board("enemy", "front")),
        create("unit_legion_pol", position=0)))

    # Soviet
    yield "event_ancestral_call", deploy(*(stat("attack", all_units("friendly", row, unrevealed_covert=False),
        number("maximum", left=0, right=number("subtract",
            left=number("count", query=board("friendly", row, unrevealed_covert=False)), right=1)))
        for row in ("front", "support")))
    yield "event_enemy_at_the_gates", deploy(stat("attack", target("all", units), 2),
        hit(target("all", units), 2))
    yield "event_the_mighty_fall", deploy(destroy(CHOSEN), required=board(veteran=True))
    yield "event_urban_fighting", deploy(effect("operation_base", target=CHOSEN, value=4),
        destroy(all_units(adjacent_to=CHOSEN, damaged_only=True, unrevealed_covert=False)), required=board())
    yield "unit_1357th_rifles", dict(effects=[
        trigger(event, stat("attack", SOURCE, 2), active_in="board") for event in ("damaged", "fully_repaired")
    ])
    for unit, count in (("unit_14th_guards_rifles", 3), ("unit_bt_7_1937", 4)):
        key = "brothers_veteran_countdown"
        extra = ([trigger("becoming_veteran", effect("grant_guard", target=SOURCE))]
            if count == 3 else [trigger("other_drawn", when(veteran(), when(subject(query("enemy", "hand")),
                hit(enemy_hq, 2))), active_in="board")])
        yield unit, veteran_bindings(unit, trigger("enter_play", remember(key, count - 1)),
            trigger("reset", remember(key, None)),
            trigger("start_turn", when(not_(veteran()), when(at_least(1, memory(key)),
                when(equals(memory(key), 1), promote(),
                    otherwise=[remember(key, number("subtract", left=memory(key), right=1))]))),
                active_in="board", turn_side="friendly"), *extra)
        yield unit + "_vet", {}
    unit = "unit_266th_guards_rifles"
    yield unit, veteran_bindings(unit, trigger("start_turn", when(not_(present(board("enemy", veteran=True))),
        promote()), active_in="board", turn_side="friendly"),
        trigger("other_played_from_hand", when(veteran(), when(subject(friends), promote(SUBJECT))),
            active_in="board"))
    yield unit + "_vet", {}
    yield "unit_49th_karachev", on("other_becoming_veteran", when(subject(foes), hit(SUBJECT, 2)),
        active_in="board")
    yield "unit_bm_13n_us6", on("before_defend", retreat(SOURCE), active_in="board")

    # USA
    yield "event_attrition", deploy(hit(CHOSEN, 2), when(matching(CHOSEN, board(veteran=True)), retreat(CHOSEN)),
        required=board())
    yield "event_battle_valor", deploy(promote(CHOSEN), *buff(CHOSEN, 2, 4), required=board())
    repaired = "field_hospital_repaired"
    yield "event_field_hospital", deploy(remember(repaired, 0),
        effect("for_each", query=board("friendly", damaged_only=True, unrevealed_covert=False), effects=[
            when(matching(BOUND, board("friendly", damaged_only=True)), heal(BOUND),
                when(matching(BOUND, friends), when(not_(matching(BOUND, board("friendly", damaged_only=True))),
                    remember(repaired, number("add", left=memory(repaired), right=1)))))]),
        draw(memory(repaired)))
    yield "event_manpower", deploy(heal(CHOSEN), fresh_copy(CHOSEN, "support"),
        required=board("friendly", damaged_only=True))
    unit = "unit_327th_pathfinders"
    yield unit, veteran_bindings(unit, trigger("deploy", when(present(board()),
        when(condition("exists", target=CHOSEN), remember("pathfinders_target", number("card_id", target=CHOSEN)),
            hit(CHOSEN, 2)))),
        trigger("other_death", when(equals(number("card_id", target=INSTIGATOR), number("card_id", target=SOURCE)),
            when(equals(number("card_id", target=SUBJECT), memory("pathfinders_target")), promote())),
            active_in="board"),
        trigger("start_turn", when(veteran(), retreat(target("random", foes))), active_in="board",
            turn_side="friendly"), targeting=board(), targeting_optional=True)
    yield unit + "_vet", {}
    yield "unit_3_inch_m5", aura(SOURCE, number("count", query=board("friendly", "front", unrevealed_covert=False)))
    unit = "unit_6th_infantry_regiment_usa"
    yield unit, veteran_bindings(unit, trigger("fully_repaired", promote(), active_in="board"),
        trigger("becoming_veteran", create("event_unity_is_strength", "hand"), effect("mark_hand_seen", target=CREATED)))
    yield unit + "_vet", {}
    adjacent = all_units(adjacent_to=SOURCE, unrevealed_covert=False)
    yield "unit_8th_marines", deploy(effect("capture", target=adjacent,
        effects=[hit(saved, 1), stat("attack", saved, 2)]))
    for unit, effect_list in (
        ("unit_seabees", [effect("operation_cost", target=SUBJECT, amount=-1), stat("attack", SUBJECT, 1)]),
        ("unit_158th_bushmasters", [repeated(number("event_amount"), hit(target("random", enemy_board), 1))]),
    ):
        yield unit, dict(effects=[trigger(event, when(test, *effect_list), active_in="board")
            for event, test in (("fully_repaired", subject(friends)),
                ("other_fully_repaired", subject(friends if unit == "unit_seabees" else units)))])


    # Pincer-specific callbacks run against the live link, which the engine clears on removal.
    partner = {"kind": "pincer_partner"}
    link = effect("pair_stat", partner=CHOSEN, stat="link", amount=0)
    linked = condition("exists", target=partner)
    yield "unit_101_infantry_regiment", dict(targeting=friends, targeting_optional=True, effects=[
        trigger("deploy", link),
        trigger("before_attack", when(linked, *buff(SOURCE, 1, 1)), active_in="board"),
        trigger("other_before_attack", when(linked, when(equals(number("card_id", target=partner),
            number("card_id", target=SUBJECT)), *buff(SUBJECT, 1, 1))), active_in="board"),
    ])
    killer = number("card_id", target=INSTIGATOR)
    kills_on_own_turn = not_(condition("and", conditions=[not_(equals(killer, number("card_id", target=member)))
        for member in (SOURCE, partner)]))
    yield "unit_me_bf_109_brothers", dict(targeting=friends, targeting_optional=True, effects=[
        trigger("deploy", link), trigger("before_other_death", when(linked,
            when(equals(number("active_side", side="friendly"), 1),
                when(equals(number("event_combat_damage"), 1), when(subject(foes),
                    when(kills_on_own_turn, effect("kredits", side="friendly", amount=1), draw()))))), active_in="board"),
    ])
    yield "unit_91st_astrakhan", on("pincer_received", *buff(SOURCE, 1, 2), active_in="board")
    yield "unit_39_panzergrenadier", deploy(effect("swap_board_positions", target=CHOSEN), required=friends, optional=True,
        **aura(SOURCE, 2, source_in_front=True))
    yield "event_gambit", deploy(effect("deploy_highest_hand_units"))
    yield "event_fortunes_of_war", deploy(effect("borrow_destruction", target=CHOSEN), required=board(has_destruction=True, unrevealed_covert=False))
    yield "event_night_bombing", deploy(destroy(CHOSEN), effect("rearrange_enemy_board"), required=board(undamaged_only=True, unrevealed_covert=False))
    yield "event_support_column", deploy(effect("grant_ability", target=CHOSEN, key="support_column", bindings=[]), required=units)
    yield "unit_tupolev_sb_2", deploy(effect("pair_stat", partner=CHOSEN, stat="target_fee", amount=2), required=friends, optional=True)
    yield "unit_kings_own_scottish", deploy(effect("pair_stat", partner=CHOSEN, stat="redirect_damage", amount=0), required=friends, optional=True)
    spear_count = "spearhead_targets"
    yield "event_spearhead", deploy(remember(spear_count, 1), effect("for_each", query=board(adjacent_to=CHOSEN),
        effects=[remember(spear_count, number("add", left=memory(spear_count), right=1)), destroy(BOUND)]),
        destroy(CHOSEN), *buff(all_units("friendly"), memory(spear_count), memory(spear_count)), required=friends)
    yield "unit_35th_infantry_regiment", on("other_move_to_frontline", when(subject(board("enemy", "front")),
        *buff(all_units("friendly"), 1, 1)), active_in="board")
    yield "unit_beriev_be_4", dict(combat={"discounts_friendly_units": True}, effects=[
        trigger(event, when(subject(board("friendly")), retreat(SOURCE)), active_in="board")
        for event in ("other_played_from_hand", "other_covert_played_from_hand")])
    yield "unit_48th_armored_infantry", dict(combat={"adjacent_damage_reduction": True})
    ironman_turn = "ironman_frontline_turn"
    entering_front = remember(ironman_turn, number("turn"))
    elapsed = number("subtract", left=number("turn"), right=memory(ironman_turn))
    completed_turns = number("divide", left=number("add", left=elapsed, right=1), right=2)
    yield "unit_133rd_ironman", dict(combat={"covert": True}, effects=[
        trigger("move_to_frontline", when(matching(SOURCE, board(unrevealed_covert=True)), entering_front)),
        trigger("location_moved", when(equals(number("event_new_location"), 7),
            when(not_(equals(number("event_old_location"), 7)),
                when(matching(SOURCE, board(unrevealed_covert=True)), entering_front)))),
        trigger("reset", remember(ironman_turn, None)),
        trigger("revealed", when(at_least(1, memory(ironman_turn)), when(at_least(1, completed_turns),
            hit(enemy_hq, number("multiply", left=completed_turns, right=3))))),
    ])


def brothers_in_arms_review_notes(report, catalog, static_order, available):
    reasons = {
        "event_escort_group": "Verify the generated Materials and Armaments timers, including reset when they leave the deck.",
        "unit_kings_own_scottish": "Redirect damage between Pincer partners without a loop, preserving source and combat attribution.",
        "event_support_column": "Maintain a granted adjacency aura and remove it on reset, suppression or when the unit leaves.",
        "unit_101_infantry_regiment": "Dispatch a Pincer attack callback on either linked unit.",
        "unit_39_panzergrenadier": "Swap two board positions atomically and dispatch both native movement callbacks.",
        "unit_me_bf_109_brothers": "Attribute a linked unit's combat kill before handing out the card and kredit.",
        "unit_stuka_brothers": "Differentiate the initial Veteran conversion from the Veteran's later combat kill.",
        "unit_35th_infantry_regiment": "Match the native frontline movement-reason filter so forced movement only fires where appropriate.",
        "event_gambit": "Directly play both side's highest-cost unit, with native tie-breaking and full row behavior.",
        "event_spearhead": "Count units actually destroyed by the sequence, including callbacks that rescue units.",
        "unit_91st_astrakhan": "Dispatch PincerEffectReceived for the recipient of the link.",
        "unit_beriev_be_4": "Synchronize the unit discount across draws, spawns and retreat/suppression.",
        "unit_tupolev_sb_2": "Apply and remove a source-scoped target surcharge with the Pincer link.",
        "event_fortunes_of_war": "Temporarily run enemy Destruction as the caster's side, with the native removal semantics.",
        "event_night_bombing": "Match native position and row rerolls, movement callbacks and frontline ownership.",
        "unit_133rd_ironman": "Track the Covert unit's frontline turns and reveal phase without leaking the hidden instance.",
        "unit_48th_armored_infantry": "Apply adjacency-based reduction during both native damage calculation stages.",
    }
    for name, why in reasons.items():
        row = report.get("card_" + name)
        if row and row["status"] == "needs review":
            row.update(status="missing engine rule", reason=why)
    for short in ("event_partnership", "event_strong_bond"):
        row = report["card_" + short]
        if row["status"] == "missing generated cards":
            row.update(status="missing random pool definitions",
                reason="The native static pool is required in client order, including out-of-set candidates.")
    sword = "card_unit_kokuras_sword"
    if report[sword]["status"] == "missing generated cards":
        ground = static_pool(catalog, static_order, sword, "Japan", set(GROUND), 99)
        report[sword].update(status="missing random pool definitions", pool_size=len(ground),
            cards=[n for n in ground if n not in available],
            reason="Destruction transfer is implemented. The full Japanese ground pool is required in client order.")
    short = "event_stand_together_brothers"
    row = report["card_" + short]
    if row["status"] == "needs review":
        tanks = static_pool(catalog, static_order, "card_" + short, "Soviet", {"tank"}, 99)
        row.update(status="missing random pool definitions", pool_size=len(tanks),
            cards=[n for n in tanks if n not in available],
            reason="Resolve the same-cost tank pool and validate that the selected sacrifice has a native match.")


def winter_war_recipes(catalog, static_order):
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    count = lambda q: number("count", query=q)
    present = lambda q: condition("any", query=q)
    absent = lambda q: condition("not", condition=present(q))
    at_least = lambda limit, value: condition("less_or_equal", left=limit, right=value)
    memory = lambda key: number("memory", target=SOURCE, key=key)
    remember = lambda key, value: effect("memory", target=SOURCE, key=key, value=value)
    destroy = lambda to: effect("destroy", target=to)
    pin = lambda to: effect("pin", target=to)
    suppress = lambda to: effect("suppress", target=to)
    hit = lambda to, amount: effect("damage", target=to, amount=amount)
    draw = lambda amount=1: effect("draw", side="friendly", count=amount)
    grants = lambda to, key, *bindings: effect("grant_ability", target=to, key=key, bindings=list(bindings))
    friendly_all = target("all", friends)
    visible_all = target("all", units)
    gain = lambda n: effect("kredits", side="friendly", amount=n)
    veteran = lambda: effect("make_veteran", target=SOURCE)
    op = lambda to: number("operation", target=to)
    cost_down = lambda to, n: effect("operation_cost", target=to, amount=n)
    adjacent = lambda to: all_units(adjacent_to=to, unrevealed_covert=False)
    self_id = number("card_id", target=SOURCE)
    src_killed = equals(number("card_id", target=INSTIGATOR), self_id)
    own_hq_damaged = equals(number("card_id", target=SUBJECT), number("card_id", target=own_hq))
    ally_alpine = condition("and", conditions=[subject(board("friendly", alpine=True)),
        condition("not", condition=equals(number("event_method"), 5))])
    light = "unit_light_infantry"
    first = equals(number("choose_one"), 0)

    yield "event_bomber_run_brit", deploy(when(present(board("friendly", kind="bomber", min_attack=5)),
        hit(CHOSEN, 5), otherwise=[hit(CHOSEN, 2)]), required=units)
    yield "event_entrenched", deploy(stat("attack", CHOSEN, 3),
        effect("keyword", target=CHOSEN, keyword="fury", enabled=True), grants(CHOSEN, "salvage"),
        required=board("friendly", guard_only=True, unrevealed_covert=False))
    # BP asset registry scan excludes widget Blueprints before the swap removal.
    # These are the eligible British and American bombers in that scan order.
    ingenuity_bombers = [
        "blenheim_mk_iv", "manchester_ia", "pb2y_coronado", "albacore",
        "hampden", "hudson", "lancaster", "lancaster_biii",
        "skua_mk_ii", "stirling", "swordfish", "sb2c_helldiver",
        "pb4y_2_privateer", "short_sunderland", "short_wellington", "blenheim_mk_i",
        "vildebeest", "shark_mk_iii", "pby_catalina", "b_17_f",
        "baltimore_mk_iii", "barracuda_21", "beaufighter_tf_mk_x", "tbf_avanger",
        "sbd3_dauntless", "mosquito_bomber", "b_26_marauder", "b_25_mitchell",
        "b_24", "b_17", "a_24_banshee", "a26_invader",
        "a20_havoc", "stirling_mk_iii", "b_29_super_fortress", "b_25h",
        "halifax", "raf_mitchell", "tiger_moth",
    ]
    ingenuity_pool = ["card_unit_" + name for name in ingenuity_bombers]
    ingenuity_pool += ["card_unit_b_24_j", "card_unit_b_24_d"]
    yield "event_ingenuity", deploy(effect("sample_cards", pool=ingenuity_pool,
        count=3, include_spawnable=True, effects=[effect("create_selected", side="friendly", zone="hand")]))
    yield "unit_3rd_canadian_division", dict(combat={"discounts_salvaged_units": True})
    yield "unit_raf_mitchell", dict(combat={"salvage_when_guarded": True})
    yield "unit_sdf", aura(all_units("friendly", exclude_source=True, unrevealed_covert=False),
        count(board("friendly", guard_only=True, unrevealed_covert=False)))
    yield "event_honor_and_loyalty", deploy(effect("steal_to_deck", target=CHOSEN), draw(2), required=friends)

    yield "event_alpenfestung", deploy(effect("discard_top", side="friendly", count=10),
        effect("set_stat", target=own_hq, stat="defense", value=25, set_maximum=True))
    kinds = number("distinct_kinds", side="friendly", include_tanks=True)
    yield "event_focused_attack_ger", deploy(remember("focused_types", kinds), *(
        step for unit_kind in ("infantry", "tank") for step in buff(all_units("friendly", kind=unit_kind,
            unrevealed_covert=False), memory("focused_types"), memory("focused_types"))))
    source = "card_event_mountain_offense"
    nation_pool = {card for faction in (*FACTIONS, "France", "Italy", "Poland")
        for card in static_pool(catalog, static_order, source, faction, set(GROUND), 3)}
    yield "event_mountain_offense", deploy(*(effect("create_random", side="friendly", zone="support", pool=[card
        for card in static_order if card in nation_pool and catalog[card]["flags"].get("hasAlpine")
        and catalog[card]["raw"].get("kredits") == cost]) for cost in (1, 2, 3)))
    yield "event_pummel", deploy(suppress(CHOSEN), when(at_least(number("kredit_cost", target=CHOSEN), 3),
        destroy(CHOSEN)), required=units)
    yield "unit_139_gebirgsjager", dict(**on("other_enter_play", when(ally_alpine, hit(enemy_hq, 2)),
        active_in="board"), combat={"alpine": True})
    yield "unit_13_gebirgsjager", dict(**on("other_enter_play", when(ally_alpine, *buff(SOURCE, 1, 1)),
        active_in="board"), combat={"alpine": True})
    yield "unit_20_panzergrenadier", deploy(*create_seen_in_hand("unit_panzer_35_t"),
        *create_seen_in_hand("event_combined_arms"))
    yield "unit_64_panzergrenadier", dict(veteran_upgrade="card_unit_64_panzergrenadier_vet", effects=[
        trigger("start_turn", veteran(), active_in="front", turn_side="friendly"), trigger("becoming_veteran", gain(2))])
    yield "unit_64_panzergrenadier_vet", {}
    yield "unit_jet_protoype_a", deploy(effect("discard_top_even_operation", count=6))
    yield "unit_panther_d_winter", on("damage", when(equals(number("active_side", side="friendly"), 1),
        when(equals(number("event_combat_damage"), 1), when(equals(number("event_counter_damage"), 0),
            hit(enemy_hq, number("event_amount"))))), active_in="board")
    yield "event_vanguard_ita", deploy(effect("grant_blitz", target=CHOSEN), grants(CHOSEN, "vanguard",
        trigger("damage", stat("defense", own_hq, number("event_amount")), active_in="board")),
        required=board("friendly", alpine=True, unrevealed_covert=False))
    yield "unit_fiat_br_20", deploy(create("unit_3rd_alpini"), create("unit_3rd_alpini"))

    yield "event_forced_surrender", deploy(pin(CHOSEN), effect("for_each", query=foes,
        effects=[when(condition("pinned", target=BOUND), effect("change_pin", target=BOUND, amount=2))]), required=units)
    random_enemy = target("random", query("enemy", "board", unrevealed_covert=False))
    yield "unit_3rd_maizuru_snlf", dict(**on("other_enter_play", when(ally_alpine, effect("bind", target=random_enemy,
        effects=[hit(BOUND, 1), when(matching(BOUND, foes), pin(BOUND))])), active_in="board"), combat={"alpine": True})
    spots = condition("not", condition=matching(CHOSEN, board("friendly", "front")))
    duplicate = lambda row: fresh_copy(CHOSEN, row, position=number("add", left=number("position", target=CHOSEN), right=1))
    buffs = [*buff(CHOSEN, 1, 1), cost_down(CHOSEN, -1), *buff(CREATED, 1, 1), cost_down(CREATED, -1)]
    yield "event_hammer_home", deploy(when(spots, duplicate("support"), *buffs,
        otherwise=[duplicate("front"), *buffs]),
        required=board("friendly", tag="exile", unrevealed_covert=False))

    air = board("friendly", air_only=True, unrevealed_covert=False, min_defense_expr=1, registration_order=True)
    yield "event_claim_the_skies", deploy(effect("bind", target=target("strongest", air), effects=[
        *buff(BOUND, 1, 1), effect("fight_as", dealer=BOUND, target=CHOSEN)]), required=foes,
        play_requirement=present(air))
    yield "event_depths_of_winter", deploy(effect("replace_board_units", card="card_"+light))
    no_front = condition("not", condition=condition("and", conditions=[absent(board("enemy", "front")),
        condition("less_or_equal", left=count(board(area="front")), right=4)]))
    yield "event_line_of_engagement", deploy(create(light), when(no_front, create(light), otherwise=[create(light, "front")]))
    yield "event_push", deploy(hit(own_hq, 3), hit(CHOSEN, number("hq_damage_this_turn", side="friendly")),
        required=query("enemy", "board", unrevealed_covert=False))
    storm = "winter_snowstorm"
    stamp = grants(BOUND, storm)
    adjust_cost = effect("sourced_operation_cost", target=BOUND, amount=number("subtract", left=4, right=op(BOUND)))
    coat = lambda to: effect("for_targets", target=to, effects=[when(condition("not", condition=condition("has_ability",
        target=BOUND, key=storm, own_source=True)), adjust_cost, stamp)])
    yield "event_snowstorm", dict(effects=[trigger("deploy", remember(storm, 1), coat(visible_all)),
        trigger("other_enter_play", when(at_least(1, memory(storm)), when(subject(units), coat(SUBJECT))), active_in="discard"),
        trigger("other_reset", when(at_least(1, memory(storm)), when(subject(units), coat(SUBJECT))), active_in="discard"),
        trigger("start_turn", remember(storm, None), effect("sourced_operation_cost", target=all_units(area="any"),
            amount=0, remove=True), effect("remove_ability", target=all_units(area="any"), key=storm),
            active_in="discard", turn_side="friendly")])
    yield "event_special_reinforcements", deploy(effect("recover_last_destroyed_unit"))
    yield "unit_122nd_korsun", dict(combat={"discount_friendly_board": True})
    yield "unit_146th_infantry_regiment", deploy(when(at_least(3, count(friends)), *buff(SOURCE, 1, 2)))
    yield "unit_252nd_RIFLES", dict(veteran_upgrade="card_unit_252nd_RIFLES_vet", effects=[
        trigger("other_damage", when(condition("not", condition=equals(number("is_veteran", target=SOURCE), 1)),
            when(own_hq_damaged, stat("attack", SOURCE, 1),
                when(at_least(6, number("attack", target=SOURCE)), veteran()))), active_in="board"),
        trigger("becoming_veteran", grants(SOURCE, "cantBePinned"), grants(SOURCE, "cantBeSuppressed")),
    ])
    yield "unit_252nd_RIFLES_vet", dict(combat={"cannot_be_pinned": True, "cannot_be_suppressed": True,
        "ground_combat_damage_reduction": 1})
    yield "unit_334th_mountain_rifles", dict(combat={"alpine": True})
    yield "unit_67th_baranovichi", dict(combat={"gives_light_infantry_alpine": True})
    yield "unit_t_34_85_1944", dict(combat={"guard_blitz_with_three_units": True})
    yield "unit_t_35_winter", on("end_turn", hit(target("all", query("any", "board", kind="hq")), 1),
        active_in="board", turn_side="friendly")

    yield "event_duress", deploy(suppress(CHOSEN), required=units)
    tax = "winter_grim_day"
    yield "event_grim_day", dict(effects=[trigger("deploy", remember(tax, 1)),
        trigger("before_start_turn", remember(tax, None), active_in="discard", turn_side="friendly")])
    seen_bomber = effect("mark_hand_seen", target=CREATED)
    yield "event_production_order", deploy(when(first, create("unit_b_24_d", "hand"), seen_bomber,
        otherwise=[create("unit_b_24_j", "hand"), seen_bomber]), choose_one_count=2)
    yield "unit_b_24_d", dict(combat={"discount_with_expensive_operations": 3})
    yield "unit_b_24_j", deploy(suppress(CHOSEN), suppress(adjacent(CHOSEN)), required=foes, optional=True)
    yield "event_supply_priorities", deploy(when(first, hit(visible_all, 1), otherwise=[heal(visible_all)]), choose_one_count=2)
    yield "event_vicious_salvo", deploy(effect("capture", target=adjacent(CHOSEN),
        effects=[hit(CHOSEN, 3), suppress({"kind": "saved"})]), required=units)
    march = "winter_march_cost"
    yield "event_victory_march", deploy(remember(march, 0), effect("for_each", query=friends, effects=[
        remember(march, number("add", left=memory(march), right=op(BOUND))),
        cost_down(BOUND, number("subtract", left=0, right=op(BOUND)))]), stat("defense", own_hq, memory(march)))
    costly = at_least(3, op(SUBJECT))
    unit_play = subject(board("friendly"))
    yield "unit_13th_engineers_battalion", on("before_other_played_from_hand", when(unit_play,
        when(costly, effect("extra_slot", side="friendly", gain=True))), active_in="board")
    yield "unit_142nd_infantry_regiment", on("other_death", when(src_killed, when(subject(board("enemy", "discard")),
        stat("defense", own_hq, 2))), active_in="board")
    yield "unit_devils_brigade", deploy(when(matching(CHOSEN, board("enemy", alpine=True)), destroy(CHOSEN),
        otherwise=[hit(CHOSEN, 1)]), required=query("enemy", "board", unrevealed_covert=False), optional=True,
        combat={"alpine": True})
    yield "unit_les_terribles", on("before_other_played_from_hand", when(unit_play, when(costly, draw())), active_in="board")
    yield "unit_m10_a1", deploy(suppress(CHOSEN), required=foes, optional=True)

    # Out-of-set candidates for the two Winter War static pools.
    played_infantry = number("played_count", side="friendly", kind="infantry", faction="Britain", turn_offset=2)
    yield "unit_baltimore_mk_iii", deploy(when(at_least(1, played_infantry), hit(CHOSEN, 3)),
        required=foes, optional=True)
    yield "unit_pb2y_coronado", dict(**on("drawn", create("unit_brewster_f2a", position=0),
        effect("mark_hand_seen", target=SOURCE), active_in="hand"), **aura(all_units("friendly", kind="fighter"), 1))
    yield "unit_stirling_mk_iii", deploy(effect("create_in_deck", card="card_event_carpet_bombing",
        side="friendly", count=1, shuffle=True))
    conversion = "bergmann_convert_turn"
    yield "unit_bergmann_battalion", dict(**on("other_converted", when(subject(board("friendly", "any")),
        when(condition("not", condition=equals(memory(conversion), number("turn"))),
            remember(conversion, number("turn")), draw())), active_in="board"), combat={"alpine": True})
    pending = "is_kurmark_target"
    stored = "kurmark_countermeasure"
    saved = {"kind": "saved"}
    selected = {"kind": "id", "value": memory(stored)}
    hand_counter = query("friendly", "hand", inactive_countermeasure=True)
    yield "unit_kurmark_aufklarungs", dict(combat={"alpine": True}, suppression_exceptions=["end_turn"], effects=[
        trigger("deploy", effect("hand_target", query=hand_counter, effects=[
            remember(stored, number("card_id", target=saved)), effect("memory", target=saved, key=pending, value=1)])),
        trigger("end_turn", when(at_least(1, memory(stored)),
            when(matching(selected, query("friendly", "hand", countermeasure=True)),
                when(equals(number("countermeasure_active", target=selected), 0),
                    effect("activate_countermeasure", target=selected))),
            effect("memory", target=selected, key=pending, value=None), remember(stored, None)),
            active_in="any", turn_side="friendly"),
    ])



def winter_war_finland_recipes():
    units = board(unrevealed_covert=False)
    enemy_units = board("enemy")
    needs_space = lambda row: condition("less_or_equal", left=number("count",
        query=query("friendly", row)), right=4)
    at_front = matching(CHOSEN, query("friendly", "front"))
    at_support = matching(CHOSEN, query("friendly", "support"))
    after_target = number("add", left=number("position", target=CHOSEN), right=1)
    counter = effect("trigger_countermeasure", target=SOURCE)
    new_defender = effect("new_combat_defender", target=CREATED)

    yield "unit_sissi", dict(combat={"lethal": True})
    yield "event_cold_trap", on("attack_switch_target", when(at_front,
        when(needs_space("front"), counter, create("unit_sissi", "front", position=after_target), new_defender),
        otherwise=[when(at_support, when(needs_space("support"), counter,
            create("unit_sissi", position=after_target), new_defender))]),
        active_in="hand", turn_side="enemy") | {"combat": {"countermeasure": True}}
    yield "event_sisu", dict(combat={"countermeasure": True, "reflect_headquarters_damage": True})
    yield "event_motti_tactic", deploy(effect("destroy", target=CHOSEN), fresh_copy(CHOSEN), required=units)
    yield "event_white_death", deploy(effect("suppress", target=target("all", enemy_units)),
        create("unit_sissi", give_blitz=True))
    yield "event_breaking_point", deploy(effect("destroy", target=CHOSEN),
        required=board(pinned_or_suppressed=True, unrevealed_covert=False))
    sissi_bonuses = [effect("grant_blitz", target=CREATED),
        effect("grant_ability", target=CREATED, key="salvage", bindings=[])]
    yield "event_frozen_assets", deploy(
        when(at_front, create("unit_sissi", "front", position=after_target), *sissi_bonuses,
            otherwise=[create("unit_sissi", position=after_target), *sissi_bonuses]),
        required=board("friendly", unrevealed_covert=False))
    hand_units = board("friendly", "hand")
    saved = {"kind": "saved"}
    yield "event_scrap_metal", deploy(effect("hand_target", query=hand_units, effects=[
        effect("discard_cards", target=saved), draw(),
        when(matching(saved, board("friendly", "any", salvaged=True)),
            effect("kredits", side="friendly", amount=4))]),
        play_requirement=condition("any", query=hand_units))
    yield "event_strike_from_the_forest", deploy(effect("pin", target=CHOSEN),
        create("unit_sissi"), required=units)
    namesakes = all_units(unrevealed_covert=False, same_definition_as=CHOSEN, ignore_end_of_turn_variant=True)
    yield "event_through_the_ice", deploy(effect("damage", target=namesakes, amount=2), required=units)
    for name, bonus in (("unit_fiat_g_50_fi", 3), ("unit_i_stridsgruppan", 2), ("unit_t_26_fl", 2)):
        yield name, dict(combat={"damage_bonus": [
            {"kinds": GROUND + AIR, "amount": bonus, "attack_or_fight_only": True, "against_higher_attack": True}
        ]})
    enemy_count = number("count", query=enemy_units)
    yield "unit_infantry_regiment_13", deploy(*buff(SOURCE, enemy_count, enemy_count))
    yield "unit_jager_battalion_2", deploy(create("unit_sissi"))
    yield "unit_infantry_regiment_61", on("before_other_played_from_hand",
        when(subject(board("friendly", salvaged=True)), *buff(SUBJECT, 3, 3)), active_in="board")
    sissiosasto_growth = buff(SOURCE, 1, 1)
    enter_method = number("event_method")
    entered = condition("and", conditions=[subject(enemy_units),
        condition("not", condition=equals(enter_method, 4)),
        condition("not", condition=equals(enter_method, 5))])
    yield "unit_sissiosasto_5d", dict(effects=[
        trigger("other_enter_play", when(entered, *sissiosasto_growth), active_in="board"),
        trigger("other_covert_played_from_hand", when(subject(enemy_units), *sissiosasto_growth), active_in="board"),
        trigger("before_other_death", when(subject(enemy_units), *sissiosasto_growth), active_in="board"),
    ])

def covert_op_recipes(catalog, static_order):
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    enemies = query("enemy", "board", unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    any_hand = query("any", "hand")
    own_hand = query("friendly", "hand")
    other_own_units = board("friendly", exclude_source=True)
    own_units = target("all", friends)
    saved = {"kind": "saved"}
    count = lambda q: number("count", query=q)
    present = lambda q: condition("any", query=q)
    exists = lambda t: condition("exists", target=t)
    not_ = lambda c: condition("not", condition=c)
    all_ = lambda *c: condition("and", conditions=list(c))
    ge = lambda n, x: condition("less_or_equal", left=n, right=x)
    mem = lambda key, target=SOURCE: number("memory", target=target, key=key)
    remember = lambda key, value, to=SOURCE: effect("memory", target=to, key=key, value=value)
    card_id = lambda to: number("card_id", target=to)
    stored = lambda key: {"kind": "id", "value": mem(key)}
    destroy = lambda to: effect("destroy", target=to)
    hit = lambda to, n: effect("damage", target=to, amount=n)
    draw = lambda n=1: effect("draw", side="friendly", count=n)
    ready = lambda n=1: effect("kredits", side="friendly", amount=n)
    unseen = lambda side, area="board": board(side, area, unrevealed_covert=True)
    active = lambda side: equals(number("active_side", side=side), 1)
    first = equals(number("choose_one"), 0)
    choose_hand = lambda q, *steps: effect("hand_target", query=q, effects=list(steps))
    with_card = lambda to, *steps: effect("bind", target=to, effects=list(steps))
    grant = lambda to, key, *callbacks: effect("grant_ability", target=to, key=key, bindings=list(callbacks))
    developed = effect("create_selected", side="friendly", zone="hand")
    sample = lambda pool, *steps: effect("sample_cards", pool=pool, count=3, effects=[developed, *steps])
    printed = lambda to: number("kredit_cost", target=to)
    turn = number("turn")
    order = query("enemy", "discard", kind="order")
    watched = "covert_watched_unit"
    watch = remember(watched, card_id(CHOSEN))
    watched_subject = equals(card_id(SUBJECT), mem(watched))
    armed = ge(1, number("countermeasure_active", target=SOURCE))
    trigger_trap = lambda **kw: effect("trigger_countermeasure", target=SOURCE, **kw)
    def counter(bindings, **combat):
        return dict(combat=dict(countermeasure=True, **combat), effects=bindings)
    def traps(event, test, *steps):
        return trigger(event, when(armed, when(test, *steps)), active_in="hand", turn_side="enemy")
    def pool(source, faction, kinds, limit=99):
        return static_pool(catalog, static_order, "card_" + source, faction, kinds, limit)
    def covert(*bindings):
        return dict(combat={"covert": True}, effects=list(bindings))
    front_blocked = not_(all_(not_(present(board("enemy", "front"))),
        condition("less_or_equal", left=count(board(area="front")), right=4)))
    hq_damaged = lambda own: equals(card_id(SUBJECT), card_id(own))
    ctrl_orders = lambda side: number("played_count", side=side, kind="order", this_turn=True)
    salvage_cohort = "covert_seen_age"
    stamp_age = trigger("enter_play", when(matching(SOURCE, unseen("friendly")), remember(salvage_cohort, turn)))
    clear_age = trigger("reset", remember(salvage_cohort, None))
    age = number("subtract", left=turn, right=mem(salvage_cohort))
    old_enough = lambda n: all_(ge(1, mem(salvage_cohort)), ge(n * 2, age))

    source = "event_baker_street_irregulars"
    special = [card for card in pool(source, "Britain", KINDS - {"order"})
        if card in {"card_unit_7th_scottish_borderers", "card_unit_ox_and_bucks", "card_unit_5th_parachute_brigade",
            "card_unit_1st_airborne", "card_unit_6th_airlanding_brigade", "card_unit_10th_para_battalion"}
        or "subtype.commando" in catalog[card]["gameplayTags"]]
    commandos = board("friendly", tag="subtype.commando", unrevealed_covert=False)
    yield source, dict(effects=[
        trigger("deploy", sample(special, when(present(commandos), effect("queue_selection_completed")))),
        trigger("selection_completed", sample(pool(source, "Britain", {"order"}))),
    ])
    yield "event_first_responders", counter([traps("end_turn", active("enemy"), trigger_trap(),
        create("unit_5th_brigade"), when(ge(3, count(foes)), *buff(CREATED, 3, 3)))])
    yield "event_hms_talbot", counter([], prevents_lethal_hq_damage=True)
    source = "event_infiltrate"
    yield source, deploy(effect("for_each", query=commandos, effects=[effect("damage_as", dealer=BOUND,
        target=target("random", enemies), amount=count(query("enemy", "hand", card_seen=True)))]), combat={"cipher": 2})
    yield "event_lure", counter([traps("other_played_from_hand", all_(subject(order), equals(ctrl_orders("enemy"), 2)),
        trigger_trap(stop_further_actions=True))])
    source = "event_sea_embargo"
    light_air = [card for card in pool(source, "Britain", set(AIR)) if catalog[card]["raw"].get("attack", 0) <= 2]
    yield source, deploy(*buff(CHOSEN, 1, 1), when(matching(CHOSEN, board(air_only=True)), sample(light_air)), required=units)
    yield "unit_10th_para_battalion", deploy(when(ge(1, ctrl_orders("friendly")),
        *buff(SOURCE, 1, 1), effect("grant_blitz", target=SOURCE)))
    yield "unit_15th_recon_regiment", dict(targeting=units, targeting_optional=True, effects=[
        trigger("deploy", watch), trigger("other_damage", when(equals(card_id(INSTIGATOR), mem(watched)),
            *buff(SOURCE, 1, 1), effect("grant_guard", target=SOURCE)), active_in="board")])
    intel_overflow = number("subtract", left=number("event_amount"), right=count(query("enemy", "hand", card_seen=False)))
    yield "unit_7th_scottish_borderers", dict(**on("intel", when(condition("event_side", side="friendly"),
        when(equals(card_id(target("first", board("friendly", card="card_unit_7th_scottish_borderers", suppressed=False))),
            card_id(SOURCE)), when(ge(1, intel_overflow), hit(enemy_hq, intel_overflow)))), active_in="board"), combat={"cipher": 3})

    source = "event_blitz_doctrine"
    light_tanks = pool(source, "Germany", {"tank"}, 3)
    yield source, deploy(sample(light_tanks, create("event_contest_doctrine", "hand"), effect("mark_hand_seen", target=CREATED)))
    yield "event_bridge_too_far", counter([traps("end_turn", active("enemy"), trigger_trap(),
        when(front_blocked, destroy(all_units(area="front")), otherwise=[create("unit_panzer_iii_j", "front")]))])
    source = "event_contest_doctrine"
    contest = [card for card in pool(source, "Germany", {"tank"}) if catalog[card]["raw"].get("kredits", 0) >= 4]
    yield source, deploy(sample(contest), grant(own_hq, "contest_doctrine", trigger("other_played_from_hand",
        when(subject(board("friendly", kind="tank", unrevealed_covert=False)), *buff(SUBJECT, 1, 1)))))
    yield "event_foiled_plans", counter([traps("other_played_from_hand", subject(order), trigger_trap(),
        hit(enemy_hq, number("total_kredit_cost", target=SUBJECT)))])
    yield "event_hit_the_drop_point", counter([traps(event, subject(board("enemy")), trigger_trap(), effect("suppress", target=SUBJECT))
        for event in ("other_played_from_hand", "other_covert_played_from_hand")], counter_after_play=True)
    yield "event_recuperation", deploy(when(condition("pinned", target=CHOSEN), effect("unpin", target=CHOSEN),
        stat("attack", CHOSEN, 4), otherwise=[stat("attack", CHOSEN, 2)]), required=units)
    shifted = "covert_shifted"
    free_until_turn_end = lambda to: effect("kredit_cost", target=to,
        amount=number("subtract", left=0, right=number("total_kredit_cost", target=to)), temporary=True)
    yield "event_shifting_attack", dict(targeting=friends, effects=[trigger("deploy", remember(shifted, card_id(CHOSEN)),
        effect("return_to_hand", target=CHOSEN), when(matching(CHOSEN, own_hand), free_until_turn_end(CHOSEN))),
        trigger("other_reset", when(equals(card_id(SUBJECT), mem(shifted)),
            when(matching(SUBJECT, own_hand), free_until_turn_end(SUBJECT))), active_in="discard"),
        trigger("end_turn", remember(shifted, None), active_in="discard")])
    yield "event_tip_of_the_spear", deploy(destroy(CHOSEN), required=board(max_cost=3))
    source = "unit_15_aufklarungs"
    yield source, deploy(sample(pool(source, "Germany", {"gotcha"})))
    yield "unit_171_infantry_regiment", aura(SOURCE, number("if_less", left=count(other_own_units), right=1, yes=4, no=0))
    yield "unit_342_fusiliers", on("move_to_frontline", stat("attack", all_units(area="front", unrevealed_covert=False), 2))
    yield "unit_738_jager_regiment", dict(targeting=units, targeting_optional=True, effects=[trigger("deploy", watch),
        trigger("other_death", when(watched_subject, draw(), remember(watched, None)), active_in="board")])
    yield "unit_dornier_do_18g", on("other_played_from_hand", when(subject(board("friendly", "support")),
        effect("advance_units", target=SUBJECT, forced=True)), active_in="board")
    yield "unit_sturm_brigade_rhodos", on("countermeasure_triggered", when(subject(query("friendly", "discard")),
        effect("kredit_cost", target=SOURCE, amount=-2)), active_in="hand")

    yield "event_air_land_sea", deploy(effect("develop_from_deck", count=3),
        play_requirement=ge(3, count(query("friendly", "deck"))))
    level = "carrier_battle_level"
    level_up = number("add", left=3, right=mem(level))
    yield "event_carrier_battle", deploy(hit(CHOSEN, level_up), effect("create", card="card_event_carrier_battle", side="enemy", zone="hand"),
        remember(level, number("add", left=1, right=mem(level)), CREATED),
        effect("kredit_cost", target=CREATED, amount=number("add", left=1, right=mem(level))), required=query("any", "board", unrevealed_covert=False))
    yield "event_grand_plans", deploy(choose_hand(own_hand,
        effect("discard_then_draw_higher", target=saved)))
    yield "event_one_roof", deploy(draw(2), when(ge(2, number("total_slots_lost", side="friendly")), ready(4)))
    yield "unit_174th_independent", covert(trigger("after_attack", when(hq_damaged(enemy_hq), *buff(SOURCE, 1, 1), draw())))
    yield "unit_51st_recon", on("other_gained_defense", when(hq_damaged(enemy_hq), stat("attack", SOURCE,
        number("event_amount"))), active_in="board")
    yield "unit_e7k", covert(trigger("revealed", when(active("friendly"), stat("attack", SOURCE, 2))))
    yield "unit_kurume_regiment", dict(effects=[trigger("death", when(not_(ge(1, mem("kurume_ended"))),
        remember("kurume_ended", 1), effect("force_end_turn"))), trigger("start_turn", remember("kurume_ended", None),
        active_in="any", turn_side="any")])
    yield "unit_shoge_detachment", covert(trigger("death", draw()))
    yield "unit_tsu_regiment", dict(targeting=units, targeting_optional=True, effects=[trigger("deploy", watch),
        trigger("death", destroy(stored(watched)))])

    first_hidden = target("first", board("friendly", "deck", unrevealed_covert=True, registration_order=True))
    yield "event_covert_operation", deploy(with_card(first_hidden, when(exists(BOUND), fresh_copy(BOUND, "support"),
        effect("discard_cards", target=BOUND), fresh_copy(BOUND, "support"))))
    hidden_count = number("multiply", left=2, right=count(unseen("friendly")))
    eligible = board(unrevealed_covert=False)
    yield "event_field_recon", deploy(*buff(CHOSEN, hidden_count, hidden_count), required=eligible | {"infantry_or_tank": True})
    yield "event_respite", deploy(*buff(own_units, 1, 3), stat("defense", enemy_hq, 5))
    yield "event_strategic_focus", deploy(when(first, hit(all_units(ground_only=True, unrevealed_covert=False), 5),
        otherwise=[hit(all_units(air_only=True, unrevealed_covert=False), 5)]), choose_one_count=2)
    yield "event_turmoil", deploy(when(matching(CHOSEN, board(damaged_only=True)), hit(CHOSEN, 4),
        otherwise=[hit(CHOSEN, 2)]), required=units)
    yield "unit_101st_bezhitsa", covert(trigger("start_turn",
        when(matching(SOURCE, board("friendly", unrevealed_covert=False)), stat("attack", own_units, 2), ready(-2)),
        active_in="board", turn_side="friendly"))
    hidden_ends = "covert_end_count"
    yield "unit_115th_separate_btn", covert(trigger("end_turn", when(matching(SOURCE, unseen("friendly")),
        remember(hidden_ends, number("add", left=1, right=mem(hidden_ends)))), active_in="board", turn_side="friendly"),
        trigger("reset", remember(hidden_ends, None)), trigger("revealed", *buff(SOURCE,
            number("multiply", left=2, right=mem(hidden_ends)), mem(hidden_ends))))
    yield "unit_186th_recon_company", on("other_revealed", when(subject(friends), *buff(own_units, 1, 1)), active_in="board")
    add_suppressed = [create("unit_36th_cavalry"), effect("suppress", target=CREATED)]
    dealt = "rifles_damage_dealt"
    total_dealt = number("add", left=mem(dealt), right=number("event_amount"))
    veteran_status = number("is_veteran", target=SOURCE)
    damaged_units = target("all", board("friendly", damaged_only=True, unrevealed_covert=False))
    yield "unit_392nd_rifles", dict(veteran_upgrade="card_unit_392nd_rifles_vet", effects=[
        trigger("other_played_from_hand", when(all_(equals(veteran_status, 0), subject(friends)),
            stat("attack", SUBJECT, 2), hit(SUBJECT, 1)), active_in="board"),
        trigger("damage", when(equals(veteran_status, 0), when(ge(4, total_dealt),
            effect("make_veteran", target=SOURCE), otherwise=[remember(dealt, total_dealt)])), active_in="board"),
        trigger("reset", remember(dealt, None))],
        **aura(damaged_units, number("if_less", left=0, right=veteran_status, yes=2, no=0)))
    yield "unit_392nd_rifles_vet", aura(damaged_units, 2)
    yield "unit_36th_cavalry", dict(effects=[trigger("deploy", *buff(SOURCE, 3, 3), effect("grant_blitz", target=SOURCE)),
        trigger("death", *add_suppressed, *add_suppressed)])
    yield "unit_38th_guards_rifles", covert(stamp_age, clear_age, trigger("revealed", when(old_enough(3), create("unit_t_34"))))
    yield "unit_92nd_naval_brigade", covert(trigger("revealed", remember("naval_debt", 1)),
        trigger("start_turn", when(ge(1, mem("naval_debt")), ready(-3), remember("naval_debt", None)),
            active_in="board", turn_side="friendly"))
    yield "unit_97th_rifles", on("death", effect("create_in_deck", card="card_unit_414th_rifles", side="friendly", count=1, shuffle=True), draw())
    yield "unit_414th_rifles", on("death", effect("create_in_deck", card="card_unit_97th_rifles",
        side="friendly", count=1, shuffle=True), draw(3), hit(own_hq, 3))
    yield "unit_katalina", on("countermeasure_triggered", when(subject(query("enemy", "discard")), *buff(SOURCE, 2, 2)), active_in="board")
    yield "unit_su_100", aura(SOURCE, number("if_less", left=number("defense", target=SOURCE),
        right=number("max_defense", target=SOURCE), yes=4, no=0))

    yield "event_america_goes_to_war", deploy(effect("extra_slot", side="friendly", gain=True),
        when(ge(2, number("kredits", side="friendly")), draw()))
    source = "event_bomber_mafia"
    yield source, deploy(sample(pool(source, "USA", {"bomber"}), when(ge(5, number("kredits", side="friendly")),
        hit(target("all", foes), 2))))
    yield "event_firebomb", deploy(effect("firebomb", target=CHOSEN), required=units)
    outrage = lambda: create("event_retribution", "hand")
    yield "event_furor", deploy(heal(CHOSEN), outrage(), required=board("friendly", damaged_only=True, unrevealed_covert=False))
    yield "event_hidden_plans", deploy(when(first,
        with_card(target("random", board("friendly", "deck", unrevealed_covert=True)), effect("draw_cards", target=BOUND)),
        otherwise=[effect("reveal", target=CHOSEN), *buff(CHOSEN, 1, 1)]), choose_one_count=2,
        choice_targets=[None, unseen("friendly")])
    yield "event_mayhem", deploy(choose_hand(board("friendly", "hand"), effect("swap_hand_unit", target=saved)), required=friends, play_requirement=present(board("friendly", "hand")))
    retribution = [card for card in static_order if "subtype.retribution" in catalog[card]["gameplayTags"]]
    develop_retribution = lambda *steps: effect("sample_cards", pool=retribution, count=3,
        include_spawnable=True, effects=[developed, *steps])
    yield "event_retribution", deploy(develop_retribution())
    yank_seen = "yank_developed_this_turn"
    yank_installed = "yank_installed"
    yank_first = not_(ge(1, mem(yank_seen)))
    yank_other = not_(subject(query("friendly", "any", card="card_event_yank_the_army_weekly")))
    yank_offer = dict(develop_retribution(), accumulated_pool="yank_retribution_pool_copies")
    yield "event_yank_the_army_weekly", dict(effects=[
        trigger("deploy", remember(yank_installed, 1), when(not_(yank_first), yank_offer)),
        trigger("other_developed", when(all_(yank_other, yank_first), remember(yank_seen, 1),
            when(ge(1, mem(yank_installed)), effect("queue_deployment"))), active_in="any"),
        trigger("end_turn", remember(yank_seen, None), active_in="any", turn_side="any"),
        trigger("other_created_altered", when(all_(not_(yank_first),
            subject(query("friendly", "any", card="card_event_yank_the_army_weekly", exclude_source=True))),
            remember(yank_seen, 1, SUBJECT)), active_in="any")])
    yield "event_retribution1", deploy(hit(CHOSEN, 5), required=units)
    yield "event_retribution2", deploy(hit(CHOSEN, 2), draw(), required=units)
    yield "event_retribution3", deploy(hit(CHOSEN, 4), stat("defense", own_hq, 2),
        required=board("enemy", "support", unrevealed_covert=False))
    yield "event_retribution4", deploy(develop_retribution(develop_retribution()))
    yield "event_retribution5", deploy(hit(target("all", foes), 2))
    yield "event_retribution6", deploy(hit(CHOSEN, 3), draw(3),
        *(effect("extra_slot", side="friendly", gain=True) for _ in range(3)),
        *buff(own_units, 3, 3), required=enemies)
    yield "event_retribution7", deploy(grant(CHOSEN, "retribution_return",
        trigger("death", fresh_copy(SOURCE, to_original_owner=True))), required=friends)
    yield "event_retribution8", deploy(*buff(CHOSEN, 1, 1),
        effect("operation_base", target=CHOSEN, value=0), required=units)
    yield "event_retribution9", counter([traps("other_death", subject(board("friendly", "discard")),
        trigger_trap(), destroy(target("random", foes)))])
    yield "event_retribution10", deploy(hit(CHOSEN, 2), required=units)
    yield "event_retribution12", deploy(effect("repeat", count=number("attack", target=CHOSEN),
        effects=[hit(target("random", enemies), 1)]), required=friends)
    yield "event_retribution13", deploy(*buff(CHOSEN, 2, 2), effect("grant_blitz", target=CHOSEN), required=friends)
    yield "unit_103rd_cavalry_recon", covert(stamp_age, clear_age,
        trigger("revealed", when(old_enough(2), *buff(own_units, 1, 1))))
    yield "unit_121st_infantry_regiment", on("death", outrage())
    yield "unit_394th_infantry_regiment", covert(trigger("revealed", when(matching(SOURCE, board("friendly", "front")), *buff(SOURCE, 2, 2))))
    yield "unit_blue_and_gray", dict(effects=[trigger("death", outrage()),
        trigger("other_death", when(subject(board("friendly", "discard")), outrage()), active_in="board")])
    goose_ready = equals(mem("goose_turn"), turn)
    yield "unit_grumman_goose", covert(trigger("revealed", remember("goose_turn", turn)),
        trigger("after_attack", when(all_(goose_ready, hq_damaged(enemy_hq)), draw())),
        trigger("other_after_attack", when(all_(goose_ready, subject(friends),
            equals(card_id(CHOSEN), card_id(enemy_hq))), draw()), active_in="board"),
        trigger("reset", remember("goose_turn", None)))
    yield "unit_m20_scout_car", dict(targeting=units, targeting_optional=True, effects=[trigger("deploy", watch),
        trigger("other_reset", when(watched_subject, remember(watched, None)), active_in="board"),
        trigger("death", *buff(stored(watched), 1, 1))])
    yield "unit_the_deuce", dict(combat={"discounts_friendly_covert": True})




def covert_op_candidate_recipes(catalog, static_order):
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    saved = {"kind": "saved"}
    memory = lambda key: number("memory", target=SOURCE, key=key)
    remember = lambda key, value: effect("memory", target=SOURCE, key=key, value=value)
    ge = lambda low, actual: condition("less_or_equal", left=low, right=actual)
    count = lambda q: number("count", query=q)
    hit = lambda to, n: effect("damage", target=to, amount=n)
    draw = lambda: effect("draw", side="friendly", count=1)
    temp = lambda amount: effect("temporary", target=SOURCE, attack=amount)
    active = equals(number("active_side", side="friendly"), 1)
    other_giver = condition("not", condition=equals(number("card_id", target=SOURCE), number("card_id", target=INSTIGATOR)))
    last_british_infantry = ge(1, number("played_count", side="friendly",
        turn_offset=2, faction="Britain", kind="infantry"))
    defiant_buff = when(condition("and", conditions=[active, last_british_infantry]), temp(2))
    yield "unit_defiant_mk_i", dict(effects=[
        trigger("start_turn", defiant_buff, active_in="board"),
        trigger("enter_play", defiant_buff, active_in="board"),
    ])
    yield "unit_armored_car_home", on("other_drawn", when(subject(query("friendly", "any")), temp(2)),
        active_in="board")
    killed = condition("and", conditions=[
        subject(board("enemy", "any")), equals(number("event_combat_damage"), 1),
        matching(INSTIGATOR, board("friendly", "any")), active])
    conversion = effect("convert", target=target("random", query("enemy", "hand")), card="card_event_production")
    yield "unit_jagdpanzer_iv", on("other_death", when(killed, conversion))
    operated = "zimm_operations"
    growth = [remember(operated, number("add", left=memory(operated), right=1)),
        *buff(SOURCE, memory(operated), memory(operated)),
        effect("operation_cost", target=SOURCE, amount=memory(operated)),
        effect("kredit_cost", target=SOURCE, amount=memory(operated))]
    yield "unit_panther_a_zimm", dict(effects=[
        trigger("move_to_frontline", *growth, active_in="board"),
        trigger("after_attack", *growth, active_in="board"), trigger("reset", remember(operated, None))])
    yield "unit_panzer_i_dak", on("move_to_frontline", effect("grant_shock", target=SOURCE))
    yield "unit_sd_kfz_10_38", on("gained_attack", when(other_giver, temp(1)), active_in="board")
    small = board(max_cost=3, unrevealed_covert=False)
    yield "unit_maus", deploy(remember("maus_targets", count(small)),
        effect("destroy", target=target("all", small)),
        when(matching(CHOSEN, query("enemy", "board")), hit(CHOSEN,
            number("multiply", left=2, right=memory("maus_targets")))),
        required=query("enemy", "board", unrevealed_covert=False), optional=True)
    damage_progress = "panzer_iii_hq_damage"
    veteran = effect("make_veteran", target=SOURCE)
    is_veteran = number("is_veteran", target=SOURCE)
    yield "unit_panzer_iii_j_late", dict(veteran_upgrade="card_unit_panzer_iii_j_late_vet", effects=[
        *(trigger(event, when(condition("and", conditions=[
            equals(is_veteran, 0), subject(query("enemy", "board", kind="hq"))]),
            remember(damage_progress, number("add", left=memory(damage_progress), right=number("event_amount"))),
            when(ge(4, memory(damage_progress)), veteran)), active_in="board")
            for event in ("damage", "other_damage")),
        trigger("becoming_veteran", effect("grant_shock", target=SOURCE)),
        trigger("reset", remember(damage_progress, None))])
    yield "unit_panzer_iii_j_late_vet", {}
    yield "unit_panzer_iv_h", dict(veteran_upgrade="card_unit_panzer_iv_h_vet",
        **deploy(effect("fight", target=CHOSEN),
            when(matching(CHOSEN, board("enemy", "discard")), veteran), required=foes, optional=True),
        **aura(target("all", board("friendly", ground_only=True, min_attack=4, unrevealed_covert=False)),
            0, blitz=True, veteran_only=True))
    armed = ge(1, number("countermeasure_active", target=SOURCE))
    yield "event_prinz_eugen", on("other_played_from_hand",
        when(armed, when(subject(foes),
            effect("board_to_owner_deck", target=SUBJECT),
            effect("convert", target=SUBJECT, card="card_event_production"),
            effect("trigger_countermeasure", target=SOURCE))), active_in="hand", turn_side="enemy") | {
                "combat": {"countermeasure": True, "counter_after_play": True}}

    # British legal candidates reached from CovertOp's open Develop pools.
    yield "event_area_bombardment", dict(effects=[
        trigger("deploy", create("unit_lancaster"),
            when(condition("exists", target=CREATED),
                remember("lancaster_instance", number("card_id", target=CREATED)))),
        trigger("end_turn", when(ge(1, memory("lancaster_instance")),
            effect("bind", target={"kind": "id", "value": memory("lancaster_instance")}, effects=[
                when(matching(BOUND, friends), effect("board_to_owner_deck", target=BOUND),
                    effect("shuffle_deck", side="friendly"))]),
            remember("lancaster_instance", None)), active_in="discard")])
    yield "event_breakout", deploy(effect("keyword", target=CHOSEN, keyword="fury", enabled=True),
        effect("grant_shock", target=CHOSEN), required=board(veteran=True, unrevealed_covert=False))
    match_attacked_unit = condition("and", conditions=[subject(foes),
        matching(CHOSEN, board("friendly", exclude_source=True, unrevealed_covert=False))])
    yield "event_echelon", deploy(effect("grant_ability", target=target("all", friends), key="echelon",
        bindings=[trigger("other_after_attack", when(match_attacked_unit, *buff(SOURCE, 1, 1)), active_in="board")]))
    yield "event_forward_observers", deploy(hit(target("all", foes), 2), when(last_british_infantry, draw()))
    attack_equals_defense = effect("set_stat", target=CHOSEN, stat="attack", value=number("defense", target=CHOSEN))
    yield "event_chain_home", deploy(attack_equals_defense,
        effect("fight_as", dealer=CHOSEN, target=target("random", foes)), required=friends)
    yield "event_hms_formidable", deploy(attack_equals_defense,
        effect("fight_as", dealer=CHOSEN, target={"kind": "sample", "query": foes, "count": 10}), required=friends)
    pin = effect("pin", target=CHOSEN)
    yield "event_desert_dust", deploy(pin, create("unit_garrison"), create("unit_garrison"), required=units)
    cleared_pin = "creeping_barrage_target"
    yield "event_creeping_barrage", dict(targeting=units, effects=[
        trigger("deploy", remember(cleared_pin, number("card_id", target=CHOSEN)), pin),
        trigger("other_unpinned", when(equals(number("card_id", target=SUBJECT), memory(cleared_pin)),
            remember(cleared_pin, None), effect("retreat", target=SUBJECT)), active_in="discard"),
        trigger("other_reset", when(equals(number("card_id", target=SUBJECT), memory(cleared_pin)),
            remember(cleared_pin, None)), active_in="discard")])
    yield "event_home_guard", deploy(hit(CHOSEN, 2), create("unit_garrison", "hand"), required=units)
    yield "event_kangaroo_transport", deploy(effect("grant_blitz", target=CHOSEN),
        effect("grant_armor", target=CHOSEN, amount=1),
        required=board(faction="Britain", kind="infantry", unrevealed_covert=False))
    yield "event_national_service_home", deploy(stat("defense", all_units("friendly", "deck", faction="Britain"), 2),
        effect("kredit_cost", target=target("all", query("friendly", "deck", faction="Britain", kind="order")), amount=-1))
    yield "event_planned_attack", deploy(when(equals(number("choose_one"), 0),
        hit(CHOSEN, 2), create("event_plan", "hand"), otherwise=[draw(), create("event_blast", "hand")]),
        choose_one_count=2, choice_targets=[query("any", "board", unrevealed_covert=False), None])
    bond_tag = "ability.bond"
    yield "event_your_courage", deploy(effect("kredit_cost",
        target=target("all", query("friendly", "hand", tag=bond_tag)), amount=-1),
        *buff(all_units("friendly", "any", tag=bond_tag), 1, 1))

    def pool(src, faction, kinds, maximum=99):
        return static_pool(catalog, static_order, "card_" + src, faction, kinds, maximum)

    developed = effect("create_selected", side="friendly", zone="hand")
    navy = [card for card in pool("event_bpf", "Britain", KINDS | {"gotcha"})
        if "subtype.navy" in catalog[card]["gameplayTags"]]
    bpf_first_choice = "bpf_first_choice"
    yield "event_bpf", deploy(when(ge(1, memory(bpf_first_choice)),
        effect("sample_cards", pool=navy, count=3, accumulated_pool="bpf_navy_pool_copies", effects=[developed]),
        otherwise=[effect("select_card", pool=["card_event_blast", "card_event_plan", "card_event_production"],
            effects=[developed, remember(bpf_first_choice, 1), effect("queue_deployment")])]))
    yield "event_seac", deploy(effect("bind", target=target("random", query("friendly", "deck", deck_order=True, min_card_id=1001)),
        effects=[when(condition("exists", target=BOUND), effect("draw_cards", target=BOUND), fresh_copy(BOUND))]))
    from_deck = lambda side, *effects: effect("sample_deck", side=side, count=3, effects=list(effects))
    yield "event_the_rock_of_gibraltar", dict(effects=[
        trigger("deploy", from_deck("enemy", fresh_copy(BOUND), effect("queue_selection_completed"))),
        trigger("selection_completed", from_deck("friendly", fresh_copy(BOUND))),
    ],
        play_requirement=condition("and", conditions=[ge(3, count(query(side, "deck")))
            for side in ("friendly", "enemy")]))
    copied = "colossus_draw"
    grant_draw = effect("grant_ability", target=CREATED, key=copied, bindings=[])
    enemy_orders = query("enemy", "deck", kind="order", deck_order=True, countermeasure=False)
    yield "event_colossus", dict(effects=[
        trigger("deploy", when(ge(1, count(enemy_orders)),
            effect("repeat", count=3, effects=[effect("for_targets", target=target("random", enemy_orders),
                effects=[fresh_copy(BOUND, "deck"), grant_draw])]), effect("shuffle_deck", side="friendly"))),
        trigger("other_played_from_hand", when(condition("has_ability", target=SUBJECT, key=copied, own_source=True),
            draw()), active_in="discard")])
    has_navy = condition("has_ability", target=SOURCE, key="tag.subtype.navy")
    yield "unit_40_royal_marine", dict(targeting=foes, targeting_optional=True, effects=[
        trigger("deploy", effect("fight", target=CHOSEN)),
        trigger("death", when(condition("not", condition=has_navy),
            effect("board_to_owner_deck", target=SOURCE, from_discard=True),
            effect("grant_ability", target=SOURCE, key="tag.subtype.navy", bindings=[])))])
    layforce_target = equals(number("card_id", target=CHOSEN), number("card_id", target=SOURCE))
    enemy_targeted = condition("and", conditions=[layforce_target, subject(query("enemy", "any"))])
    yield "unit_layforce", dict(combat={"taxes_friendly_non_british": True}, effects=[
        trigger(event, when(enemy_targeted, *buff(SOURCE, 1, 1)), active_in="board")
        for event in ("other_before_attack", "before_other_played_from_hand")])
    pams = pool("event_pams", "Britain", {"order"}, 4)
    yield "event_pams", deploy(effect("sample_cards", pool=pams, count=3,
        effects=[developed, effect("hand_to_deck", target=CREATED, random_position=True, allow_created_discard=True),
            effect("kredit_cost", target=CREATED, amount=0, set=True)]))

    us_units = KINDS - {"order"}
    static_units = lambda src, faction, cost=99: pool(src, faction, us_units, cost)
    reprint = lambda side, zone, candidates: effect("create_random", side=side, zone=zone, pool=candidates)
    atlantic = static_units("event_atlantic_convoy", "USA", 3)
    yield "event_atlantic_convoy", deploy(*(reprint("friendly", row, atlantic) for row in ("support", "hand")))
    elites = lambda src, faction: [card for card in static_units(src, faction) if catalog[card]["rarity"] == "Unique"]
    yield "event_his_majesty_chosen", deploy(effect("sample_cards", pool=elites("event_his_majesty_chosen", "Britain"),
        count=3, effects=[developed]))
    yield "event_partnership", deploy(reprint("friendly", "support", elites("event_partnership", "USA")))
    bond_pool = [card for card in static_units("event_strong_bond", "USA") if catalog[card]["raw"].get("kredits", 0) == 3]
    yield "event_strong_bond", deploy(effect("grant_guard", target=CHOSEN),
        effect("grant_ability", target=CHOSEN, key="strong_bond", bindings=[
            trigger("start_turn", reprint("friendly", "support", bond_pool), active_in="board", turn_side="friendly")]),
        required=board("friendly", ground_only=True, unrevealed_covert=False))

    # Units reached through Atlantic Convoy, Partnership and Strong Bond.
    other_infantry = board("friendly", kind="infantry", exclude_source=True, unrevealed_covert=False)
    yield "unit_ruffians", deploy(*buff(SOURCE, count(other_infantry), count(other_infantry)))
    yield "unit_red_bull", on("start_turn", stat("attack", SOURCE, number("attack", target=SOURCE)), active_in="board")
    yield "unit_306th_regiment", deploy(when(condition("any", query=board("friendly",
        exclude_source=True, min_attack=4, unrevealed_covert=False)), draw()))
    yield "unit_1st_cavalry_troop", on("before_other_played_from_hand",
        when(subject(friends), stat("attack", SOURCE, number("operation", target=SUBJECT))), active_in="board")
    yield "unit_m3_lee_home", on("move_to_frontline", stat("attack", all_units("friendly", "deck"), 1))
    top_unit = target("first", board("friendly", "deck"))
    yield "unit_magnificent_seven", on("after_attack", *buff(top_unit, 1, 1))
    yield "unit_f6f_hellcat_home", on("after_attack", *buff(SOURCE, 1, 1), *buff(top_unit, 1, 1))
    # Match the source by its instance so several M2A4s do not grant each other Blitz.
    yield "unit_m2a4", aura(SOURCE, 0, blitz=True, source_min_attack=3)
    yield "unit_175th_infantry_regiment", deploy(effect("hand_target", query=query("friendly", "hand"),
        effects=[effect("hand_to_deck", target=saved)]))
    yield "unit_thunderbolt", deploy(effect("draw", side="friendly", count=2),
        effect("hand_target", query=query("friendly", "hand"), effects=[effect("hand_to_deck", target=saved)]))
    select_forecast = forecast_prompt()
    yield "unit_kingfisher_us", on("after_attack", when(
        equals(number("card_id", target=SUBJECT), number("card_id", target=enemy_hq)), select_forecast))
    yield "unit_duck_us", on("move_to_frontline", *buff(SOURCE, 1, 1), select_forecast)
    yield "unit_the_pompadours", on("other_played_from_hand", when(subject(query("friendly", "any", tag="ability.bond")),
        stat("defense", target("first", query("friendly", "board", kind="hq")), 1)), active_in="hand")
    yield "unit_gordon_highlanders", deploy(effect("hand_target", query=query("friendly", "hand", kind="order"),
        effects=[effect("hand_to_deck", target=saved), effect("kredit_cost", target=saved, amount=0, set=True)]))
    yield "unit_universal_carrier", dict(combat={"discounts_friendly_plans": True}, effects=[
        trigger("other_played_from_hand", when(subject(query("friendly", "any", card="card_event_plan")),
            *create_seen_in_hand("event_blast")), active_in="board")])

    yield "unit_fifth_ohio", deploy(effect("destroy", target=CHOSEN),
        required=board("enemy", max_total_stats=6, unrevealed_covert=False), optional=True)
    yield "unit_the_american_guard", deploy(effect("hand_target", query=query("friendly", "hand"), effects=[
        effect("convert", target=target("first", query("friendly", "deck")), copy_from=saved,
            card="card_unit_the_american_guard")]))
    yield "unit_the_rangers", dict(combat={"boosts_friendly_unit_direct_damage": True})
    yield "unit_black_prince", deploy(effect("retreat", target=all_units(area="front")), combat={"frontline_limit": 2})
    infantry = board("friendly", kind="infantry", unrevealed_covert=False)
    yield "unit_1st_infantry_regiment_us", on("other_enter_play", when(subject(infantry),
        effect("operation_cost", target=SUBJECT, temporary=True,
            amount=number("subtract", left=0, right=number("operation", target=SUBJECT)))), active_in="board")
    yield "unit_6th_marine_regiment", dict(combat={"free_operations_after_weather": True})
    yield "unit_l4_grasshopper", dict(combat={"discounts_friendly_shermans": True},
        **aura(all_units("friendly", unrevealed_covert=False, tag="subtype.sherman"), 0, blitz=True))
    yield "unit_calliope", deploy(effect("scatter_damage", count=2,
        target={"kind": "neighbors", "target": CHOSEN, "include_self": True}),
        required=query("enemy", "board", unrevealed_covert=False), optional=True)
    navy_played = condition("and", conditions=[equals(is_veteran, 0),
        subject(query("friendly", "any", tag="subtype.navy", exclude_source=True))])
    yield "unit_22nd_marines", dict(veteran_upgrade="card_unit_22nd_marines_vet",
        combat={"doubles_veteran_damage_with_navy": True}, effects=[
            trigger(event, when(navy_played, veteran, draw()), active_in="board")
            for event in ("before_other_played_from_hand", "countermeasure_triggered")])
    yield "unit_22nd_marines_vet", {}
    growth_used = "wolfhounds_vet_trigger"
    yield "unit_wolfhounds", dict(veteran_upgrade="card_unit_wolfhounds_vet", effects=[
        trigger("other_enter_play", when(condition("and", conditions=[subject(infantry),
            condition("not", condition=equals(number("event_method"), 5))]),
            when(equals(is_veteran, 0), *buff(SOURCE, 1, 1),
                when(ge(6, number("attack", target=SOURCE)), veteran),
                otherwise=[when(equals(memory(growth_used), 0), remember(growth_used, 1),
                    *buff(target("all", infantry), 1, 2))])), active_in="board"),
        trigger("before_start_turn", remember(growth_used, None), active_in="board", turn_side="any")])
    yield "unit_wolfhounds_vet", {}
    extra_slots = "tropic_lightning_slots"
    slot_gained = condition("and", conditions=[condition("event_side", side="friendly"), ge(1, number("event_amount"))])
    yield "unit_tropic_lightning", dict(veteran_upgrade="card_unit_tropic_lightning_vet", effects=[
        trigger("extra_slot", when(condition("and", conditions=[slot_gained, equals(is_veteran, 0)]),
            remember(extra_slots, number("add", left=1, right=memory(extra_slots))),
            when(equals(memory(extra_slots), 1), draw(),
                otherwise=[when(equals(memory(extra_slots), 2), *buff(target("all", friends), 2, 2),
                    otherwise=[veteran])])), active_in="board"),
        trigger("start_turn", when(ge(1, is_veteran), effect("select_card",
            pool=["card_event_for_freedom", "card_event_a_few_good_men", "card_event_duress"], effects=[developed])),
            active_in="board", turn_side="friendly"),
        trigger("reset", remember(extra_slots, None))])
    yield "unit_tropic_lightning_vet", {}
    yield "event_a_few_good_men", deploy(effect("sample_cards", pool=elites("event_a_few_good_men", "USA"),
        count=3, effects=[developed]))
    next_copy = "the_123s_conversion"
    linked = {"kind": "id", "value": memory(next_copy)}
    conversion_target = lambda to: [
        effect("convert", target=to, card="card_unit_the_123s", copy_from=SUBJECT),
        when(condition("exists", target=CREATED), remember(next_copy, number("card_id", target=CREATED)))]
    yield "unit_the_123s", dict(effects=[
        trigger("other_played_from_hand", when(subject(friends),
            when(matching(SOURCE, friends), *conversion_target(SOURCE),
                otherwise=[when(matching(linked, board("friendly", suppressed=False, unrevealed_covert=False)),
                    *conversion_target(linked))])), active_in="any"),
        trigger("other_reset", when(equals(number("card_id", target=SUBJECT), memory(next_copy)),
            remember(next_copy, None)), active_in="any")])

def covert_op_review_notes(report):
    for name in ("baker_street_irregulars", "blitz_doctrine", "contest_doctrine", "sea_embargo",
                 "bomber_mafia", "retribution", "retribution4", "yank_the_army_weekly"):
        row = report.get("card_event_" + name)
        if row and row["status"] == "missing generated cards":
            row.update(status="missing random pool definitions",
                       reason="Every card in the native candidate pool needs an engine definition.")
    row = report.get("card_unit_15_aufklarungs")
    if row and row["status"] == "missing generated cards":
        row.update(status="missing random pool definitions",
                   reason="Every card in the native countermeasure pool needs an engine definition.")


def blood_and_iron_recipes(catalog, static_order):
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    anyone = query("any", "board", unrevealed_covert=False)
    enemy_board = query("enemy", "board", unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    saved = {"kind": "saved"}
    created_all = {"kind": "created_all"}
    turn = number("turn")
    count = lambda q: number("count", query=q)
    exists = lambda to: condition("exists", target=to)
    present = lambda q: condition("any", query=q)
    ge = lambda low, actual: condition("less_or_equal", left=low, right=actual)
    not_ = lambda value: condition("not", condition=value)
    all_ = lambda *values: condition("and", conditions=list(values))
    add = lambda left, right: number("add", left=left, right=right)
    subtract = lambda left, right: number("subtract", left=left, right=right)
    mem = lambda key, to=SOURCE: number("memory", target=to, key=key)
    store = lambda key, value, to=SOURCE: effect("memory", target=to, key=key, value=value)
    id_of = lambda to: number("card_id", target=to)
    hq_hit = lambda to: equals(id_of(SUBJECT), id_of(to))
    stores_card = lambda key: {"kind": "id", "value": mem(key)}
    played = lambda **kw: number("played_count", side="friendly", this_turn=True, **kw)
    hit = lambda to, n: effect("damage", target=to, amount=n)
    destroy = lambda to: effect("destroy", target=to)
    gain = lambda amount: effect("kredits", side="friendly", amount=amount)
    grant = lambda to, key, *bindings: effect("grant_ability", target=to, key=key, bindings=list(bindings))
    operation = lambda to: number("operation", target=to)
    op_cost = lambda to, amount, **kw: effect("operation_cost", target=to, amount=amount, **kw)
    hand_pick = lambda q, *steps: effect("hand_target", query=q, effects=list(steps))
    advance = lambda to: effect("advance_units", target=to, forced=True)
    with_card = lambda to, *steps: effect("bind", target=to, effects=list(steps))
    strong = board("friendly", min_attack=4, unrevealed_covert=False)
    other_strong = board("friendly", min_attack=4, exclude_source=True, unrevealed_covert=False)
    front = board(area="front", unrevealed_covert=False)
    all_friends = target("all", friends)
    all_foes = target("all", foes)
    target_self = equals(id_of(CHOSEN), id_of(SOURCE))
    source_is_killer = equals(id_of(INSTIGATOR), id_of(SOURCE))
    choose_first = equals(number("choose_one"), 0)
    vet = lambda: effect("make_veteran", target=SOURCE)
    is_vet = ge(1, number("is_veteran", target=SOURCE))
    draw_one = draw()
    pin = lambda to: effect("pin", target=to)
    shock = lambda to: effect("grant_shock", target=to)
    blitz = lambda to: effect("grant_blitz", target=to)
    whose_turn = lambda side: condition("event_side", side=side)
    t34_tag = "subtype.t34"
    sherman_tag = "subtype.sherman"

    yield "event_entanglement", on("other_before_attack",
        when(ge(1, number("countermeasure_active", target=SOURCE)),
            when(matching(CHOSEN, friends),
                effect("trigger_countermeasure", target=SOURCE),
                stat("defense", CHOSEN, 2), create("unit_garrison"))),
        active_in="hand", turn_side="enemy") | {"combat": {"countermeasure": True}}
    for unit, reward in [
        ("unit_70th_brigade", [draw_one, stat("defense", own_hq, 2)]),
        ("unit_chesire_regiment", [hit(enemy_hq, 2)]),
    ]:
        yield unit, dict(effects=[
            trigger("other_after_attack", when(target_self, store("last_attacked_turn", turn)), active_in="board"),
            trigger("after_defend", store("last_attacked_turn", turn), active_in="board"),
            trigger("start_turn", when(not_(equals(mem("last_attacked_turn"), subtract(turn, 1))), *reward),
                active_in="board", turn_side="friendly")])
    yield "unit_humber_mk_iv", {}
    yield "unit_matilda_mk_iv", dict(veteran_upgrade="card_unit_matilda_mk_iv_vet", effects=[
        trigger("after_attack", when(ge(1, number("event_amount")), vet()), active_in="board"),
        trigger("start_turn", when(is_vet, pin(target("random", foes))), active_in="board", turn_side="friendly")])
    yield "unit_matilda_mk_iv_vet", {}

    burn = "blood_iron_burn_turn"
    def burn_drawn(delay=2):
        return effect("for_targets", target=created_all, effects=[
            store(burn, add(turn, delay), BOUND),
            grant(BOUND, "blood_iron_discard", trigger("end_turn", when(ge(mem(burn), turn),
                effect("discard_cards", target=SOURCE)), active_in="hand", turn_side="friendly"))])
    yield "event_dark_deeds", deploy(create("unit_sissi"), draw_one, burn_drawn())
    yield "event_prolonged_siege", deploy(draw(4), burn_drawn())
    yield "unit_infantry_regiment_36", deploy(draw_one, burn_drawn())
    sissi_units = all_units("friendly", card="card_unit_sissi", unrevealed_covert=False)
    yield "event_order_of_the_day", deploy(create("unit_sissi"), create("unit_sissi"),
        grant(sissi_units, "blood_iron_sissi_fee"))
    yield "unit_finnish_boys", dict(combat={"prevents_friendly_hand_discard": True})
    yield "unit_infantry_regiment_56", deploy(create("unit_sissi"), *buff(sissi_units, 3, 3))
    yield "unit_stug_iii_g_fin", dict(combat={"enemy_target_fee": 2})

    first_order = equals(played(kind="order"), 1)
    first_unit = equals(played(units_only=True), 1)
    yield "event_escaut_plan", deploy(advance(CHOSEN),
        when(first_order, effect("keyword", target=CHOSEN, keyword="ambush", enabled=True)), required=units)
    yield "event_free_french_navy", deploy(effect("draw_cards",
        target=target("first", board("friendly", "deck", operation_cost=3))), stat("defense", own_hq, 3))
    yield "event_saar_probe", deploy(hit(CHOSEN, 7),
        when(first_order, *create_seen_in_hand("event_cross_of_lorraine")), required=units)
    yield "unit_13e_dragons", dict(play_requirement=equals(played(units_only=True), 0))
    yield "unit_152e_regiment", dict(play_requirement=ge(6, number("slots", side="friendly")))
    yield "unit_18e_regiment", dict(effects=[
        trigger("deploy", store("french_entered", turn)),
        trigger("end_turn", when(all_(first_unit, equals(mem("french_entered"), turn)),
            effect("operation_base", target=SOURCE, value=0)), active_in="board")])
    yield "unit_5e_cuirassier", deploy(when(first_unit, create("unit_18e_regiment", "hand"), effect("mark_hand_seen", target=CREATED)))
    yield "unit_8e_tirailleurs_marocains", on("before_other_played_from_hand",
        when(subject(friends), stat("defense", own_hq, operation(SUBJECT))), active_in="board")
    yield "unit_somoa_s35", on("other_played_from_hand",
        when(all_(first_unit, subject(friends)), *buff(SUBJECT, 1, 1), op_cost(SUBJECT, -1)), active_in="board")

    yield "event_buzz_bomb", deploy(hit(CHOSEN, 1), when(equals(id_of(CHOSEN), id_of(enemy_hq)), draw_one), required=enemy_board)
    yield "event_case_blue", deploy(hit(CHOSEN, number("multiply", left=4, right=count(strong))), required=enemy_board)
    yield "event_crossfire", deploy(effect("repeat_damage_on_death", query=foes, amount=1))
    yield "event_run_the_battlefield", deploy(effect("for_each", query=strong, effects=[
        effect("random_branch", branches=[[gain(3)], buff(BOUND, 2, 2), [draw_one]])]))
    yield "unit_110_panzergrenadier", dict(combat={"boosts_strong_friendly_ground_damage": True})
    yield "unit_113_schutzen", deploy(effect("fight", target=CHOSEN), required=foes, optional=True)
    yield "unit_304_panzergrenadier", deploy(when(ge(1, number("hq_damage_this_turn", side="enemy")), *buff(SOURCE, 2, 2)))
    yield "unit_62_infantry_regiment", deploy(op_cost(CHOSEN, -1), required=friends, optional=True)
    paid = "feldhernhalle_reward_turn"
    yield "unit_feldhernhalle_rifles", on("other_played_from_hand",
        when(all_(subject(other_strong), not_(equals(mem(paid), turn))), store(paid, turn), gain(2)), active_in="board")

    yield "event_air_escort", deploy(effect("repeat_deployment",
        target=all_units("friendly", untargeted_deployment=True, suppressed=False, unrevealed_covert=False)))
    yield "event_spring_offensive", deploy(draw(2),
        effect("for_targets", target=created_all, effects=[when(matching(BOUND, board("friendly", "hand", min_attack=4)), gain(2))]))
    yield "unit_49th_infantry_regiment", deploy(when(present(other_strong), stat("defense", own_hq, 4)))
    air_count = count(board("friendly", air_only=True, exclude_source=True, unrevealed_covert=False))
    yield "unit_macchi_c_200", deploy(*buff(SOURCE, air_count, air_count))
    eligible = foes | {"hand_required": other_strong}
    yield "unit_trento_division", deploy(destroy(CHOSEN), required=eligible, optional=True)
    yield "unit_wolves_of_tuscany", aura(all_units("friendly", air_only=True, unrevealed_covert=False), 2, source_in_front=True)

    yield "event_defeat_in_detail", deploy(grant(all_friends, "defeat_in_detail",
        trigger("damage", when(hq_hit(enemy_hq), *buff(SOURCE, 1, 1)), active_in="board")))
    duty = played(definition="card_event_duty_bound")
    yield "event_duty_bound", deploy(*buff(CHOSEN, duty, duty), required=friends)
    yield "event_seek_and_destroy", deploy(grant(all_friends, "seek_and_destroy",
        trigger("after_attack", when(hq_hit(enemy_hq), draw_one), active_in="board")))
    yield "unit_cedar_division", dict(veteran_upgrade="card_unit_cedar_division_vet", effects=[
        trigger("before_start_turn", when(ge(number("slots", side="friendly"), 4),
            vet()), active_in="board", turn_side="friendly"),
        trigger("before_start_turn", when(all_(is_vet, equals(count(query("friendly", "hand")), 0)),
            draw(2)), active_in="board", turn_side="friendly")])
    yield "unit_cedar_division_vet", {}
    yield "unit_type_4_chi_to", aura(all_units("friendly", shock=True, unrevealed_covert=False), 2)

    yield "event_frontal_defense", deploy(grant(CHOSEN, "front_defense_all",
        trigger("end_turn", hit(target("all", units), 1), active_in="board", turn_side="friendly")), required=friends)
    expiry = "romanian_expiry"
    yield "event_romanian_bridgehead", deploy(*buff(CHOSEN, 2, 2), blitz(CHOSEN),
        store(expiry, add(turn, 2), CHOSEN), grant(CHOSEN, "romanian_bridgehead",
            trigger("end_turn", when(ge(mem(expiry), turn), destroy(SOURCE)), active_in="board",
                turn_side="any")), required=units)
    yield "event_zamosc_uprising", deploy(effect("retreat", target=CHOSEN), required=units)
    dead = count(board(area="any", destroyed_on_turn=turn))
    yield "unit_24th_uhlan", on("end_turn", when(equals(dead, 0), hit(SOURCE, 1)), active_in="board")
    yield "unit_4tp", on("after_attack", when(hq_hit(enemy_hq), destroy(SOURCE)), active_in="board")
    yield "unit_danuta", on("start_turn", create("unit_4tp", give_blitz=True),
        grant(CREATED, "danuta_expiry", trigger("end_turn", destroy(SOURCE), active_in="board")),
        active_in="board", turn_side="friendly")
    draws = "iron_division_draws"
    yield "unit_iron_division", dict(effects=[
        trigger("start_turn", draw_one, store(draws, add(mem(draws), 1)),
            when(ge(3, mem(draws)), destroy(SOURCE)), active_in="board"),
        trigger("reset", store(draws, None))])

    yield "event_front_formation", deploy(grant(own_hq, "front_formation",
        trigger("start_turn", effect("damage_as", dealer={"kind": "giver"}, target=SOURCE, amount=1),
            create("unit_t_34eot"), active_in="board", turn_side="friendly")))
    tanks_in_hand = board("friendly", "hand", kind="tank")
    yield "event_hull_down", deploy(hand_pick(tanks_in_hand, grant(saved, "hull_down", trigger("deploy",
        *buff(SOURCE, 1, 2), effect("fight", target=target("random", foes))))),
        play_requirement=present(tanks_in_hand))
    yield "event_iron_victory", deploy(effect("discard_then_create", card="card_unit_t_34", operation_cost=1))
    ground = board(ground_only=True, unrevealed_covert=False)
    yield "event_shock_tactics", deploy(when(choose_first, blitz(CHOSEN),
        when(present(strong), shock(CHOSEN)), otherwise=[shock(CHOSEN), when(present(strong), blitz(CHOSEN))]),
        choose_one_count=2, choice_targets=[ground, ground])
    t34 = all_units("friendly", tag=t34_tag, unrevealed_covert=False)
    yield "event_turning_point", dict(effects=[trigger("deploy", store("turning_point_turn", turn),
        effect("for_targets", target=t34, effects=[op_cost(BOUND, subtract(0, operation(BOUND)), temporary=True),
            effect("grant_temporary_excess", target=BOUND)])),
        trigger("other_enter_play", when(all_(equals(mem("turning_point_turn"), turn),
            subject(board("friendly", tag=t34_tag, unrevealed_covert=False))),
            op_cost(SUBJECT, subtract(0, operation(SUBJECT)), temporary=True),
            effect("grant_temporary_excess", target=SUBJECT)), active_in="discard")])
    vystrel = "vystrel_target"
    yield "event_vystrel_course", dict(targeting=board("friendly", infantry_or_tank=True, unrevealed_covert=False), effects=[
        trigger("deploy", store(vystrel, id_of(CHOSEN))),
        trigger("start_turn", when(matching(stores_card(vystrel), friends),
            *buff(stores_card(vystrel), 3, 3)), store(vystrel, None), active_in="discard"),
        trigger("other_reset", when(equals(id_of(SUBJECT), mem(vystrel)),
            store(vystrel, None)), active_in="discard")])
    armoured_deployment = subject(board("friendly", kind="tank", min_attack=4, unrevealed_covert=False))
    yield "unit_12th_guards_mechanised", dict(veteran_upgrade="card_unit_12th_guards_mechanised_vet", effects=[
        trigger("before_other_played_from_hand", when(armoured_deployment, vet()), active_in="board"),
        trigger("becoming_veteran", draw(2), active_in="board")])
    yield "unit_12th_guards_mechanised_vet", {}
    yield "unit_269th_rifles", dict(veteran_upgrade="card_unit_269th_rifles_vet", effects=[
        trigger("before_other_played_from_hand", when(armoured_deployment, vet()), active_in="board")],
        **aura(all_units("friendly", kind="tank", unrevealed_covert=False), 0, operation=-1, veteran_only=True))
    yield "unit_269th_rifles_vet", {}
    yield "unit_204th_guards", on("other_death", when(all_(source_is_killer,
        ge(1, number("event_combat_damage"))), shock(SOURCE)), active_in="board")
    yield "unit_4th_guards_rifles", on("other_drawn", when(subject(query("enemy", "any")),
        effect("kredit_cost", target=SOURCE, amount=-1)), active_in="hand")
    yield "unit_57th_rifles", on("other_enter_play", when(subject(board("friendly", tag=t34_tag, unrevealed_covert=False)),
        effect("fight_as", dealer=SUBJECT, target=target("random", foes))), active_in="board")
    yield "unit_654_rifles", deploy(create("unit_t_70"), shock(CREATED))
    yield "unit_t_34_76d", on("death", with_card(target("first", board("friendly", "deck", tag=t34_tag)),
        effect("draw_cards", target=BOUND), effect("kredit_cost", target=BOUND, amount=-2)))
    yield "unit_t_34_85_1945", dict(combat={"cannot_be_suppressed": True, "cannot_lose_shock": True})

    yield "event_air_corps_ferrying", deploy(when(ge(5, number("kredits", side="friendly")),
        *buff(all_friends, 1, 1), otherwise=buff(CHOSEN, 1, 1)), required=friends)
    yield "event_bocage_warfare", deploy(grant(CHOSEN, "bocage_warfare",
        trigger("move_to_frontline", *buff(SOURCE, 2, 2), active_in="board")),
        required=board(area="support", unrevealed_covert=False))
    tank = board("friendly", kind="tank", unrevealed_covert=False)
    duplicate = [op_cost(CREATED, -2), when(matching(CREATED, board(tag=sherman_tag)),
        stat("attack", CREATED, number("attack", target=CREATED)))]
    yield "event_hell_on_wheels", deploy(when(matching(CHOSEN, board("friendly", "front")),
        fresh_copy(CHOSEN, "front"), *duplicate, otherwise=[fresh_copy(CHOSEN, "support"), *duplicate]),
        required=tank)
    yield "event_pontoon_bridge", deploy(when(matching(CHOSEN, strong),
        effect("operation_base", target=CHOSEN, value=0)), *buff(CHOSEN, 1, 2), required=friends)
    us_hand = board("friendly", "hand", faction="USA")
    yield "event_women_at_work", deploy(hand_pick(us_hand,
        effect("kredit_cost", target=saved, amount=subtract(0, operation(saved)))), play_requirement=present(us_hand))
    yield "unit_2nd_michigan", on("other_operation_spent", when(all_(subject(friends),
        ge(3, number("event_amount"))), gain(2)), active_in="board")
    shermans = board("friendly", tag=sherman_tag, unrevealed_covert=False)
    yield "unit_62nd_armored_infantry", deploy(when(present(shermans),
        *buff(target("all", shermans), 2, 2), otherwise=create_seen_in_hand("unit_m4_sherman")))


    yield "event_molotov_cocktail_fin", dict(targeting=anyone, effects=[
        trigger("deploy", hit(CHOSEN, 2), effect("discard_random", side="enemy", count=1)),
        trigger("end_turn", effect("discard_cards", target=SOURCE), active_in="hand", turn_side="friendly")])
    yield "unit_me_bf_109_fin", on("after_attack", when(hq_hit(enemy_hq),
        effect("draw_enemy_top"), burn_drawn(0)), active_in="board")
    glide = "glide_target"
    glide_turn = "glide_entered"
    is_glide_target = equals(id_of(SUBJECT), mem(glide))
    yield "event_glide_bombing", dict(targeting=units, effects=[
        trigger("deploy", store(glide, id_of(CHOSEN)), store(glide_turn, turn), effect("sourced_attack",
            target=CHOSEN, amount=subtract(0, number("attack", target=CHOSEN)))),
        trigger("start_turn", when(ge(1, mem(glide)), effect("sourced_attack",
            target=stores_card(glide), amount=0, remove=True), store(glide, None)), active_in="discard"),
        trigger("other_death", when(all_(is_glide_target, equals(mem(glide_turn), turn)), draw_one), active_in="discard"),
        *(trigger(event, when(is_glide_target, store(glide, None)), active_in="discard")
            for event in ("other_reset", "other_suppressed"))])
    destroyed = "190th_guard_kills"
    yield "unit_190th_guard_rifles", dict(veteran_upgrade="card_unit_190th_guard_rifles_vet",
        combat={"cannot_move": True, "cannot_attack": True, "restrictions_end_when_veteran": True},
        effects=[trigger("other_death", when(all_(not_(is_vet), subject(board("enemy", "any")),
            matching(INSTIGATOR, query("friendly", "any"))), store(destroyed, add(mem(destroyed), 1)),
            when(ge(4, mem(destroyed)), vet())), active_in="board"),
            trigger("becoming_veteran", effect("grant_guard", target=SOURCE), active_in="board"),
            trigger("start_turn", when(is_vet, shock(SOURCE)), active_in="board", turn_side="friendly"),
            trigger("reset", store(destroyed, None))])
    yield "unit_190th_guard_rifles_vet", {}
    sherman_pool = {card for faction in (*FACTIONS, "Finland", "Poland", "France", "Italy")
        for card in static_pool(catalog, static_order, "card_unit_cyclone_division", faction, KINDS - {"order"}, 99)
        if sherman_tag in catalog[card]["gameplayTags"]}
    sherman_pool = [card for card in static_order if card in sherman_pool]
    random_sherman = lambda **kw: effect("create_random", side="friendly", zone="hand", pool=sherman_pool, **kw)
    shermans_played = "cyclone_shermans_played"
    yield "unit_cyclone_division", dict(veteran_upgrade="card_unit_cyclone_division_vet", effects=[
        trigger("deploy", when(not_(is_vet), random_sherman())),
        trigger("other_played_from_hand", when(all_(not_(is_vet), subject(shermans)),
            store(shermans_played, add(mem(shermans_played), 1)),
            when(ge(2, mem(shermans_played)), vet())), active_in="board"),
        trigger("start_turn", when(is_vet, random_sherman(give_blitz=True)), active_in="board", turn_side="friendly"),
        trigger("reset", store(shermans_played, None))])
    yield "unit_cyclone_division_vet", {}

def blood_and_iron_review_notes(report):
    remaining = {
        "card_event_glide_bombing": "A persistent zero-attack source modifier with independent reset, suppression, owner turn and destruction handling.",
        "card_event_molotov_cocktail_fin": "The played order remains in hand and expires on its owner's end-of-turn.",
        "card_unit_me_bf_109_fin": "Move an opponent's drawn instance to the attacker's hand and expire it there.",
        "card_unit_190th_guard_rifles": "Veteran transition has to remove the printed movement and attack restrictions.",
        "card_unit_cyclone_division": "The Veteran repeatedly creates from the complete native US Sherman pool.",
    }
    for name, reason in remaining.items():
        if name in report and report[name]["status"] == "needs review":
            report[name].update(status="missing engine rules", reason=reason)


def naval_warfare_pool(catalog, static_order, source, eligible):
    include_reserved = catalog[source]["raw"].get("isReserved", False)
    return [card_id for card_id in static_order
            if (card := catalog[card_id])["cardSet"] in ACTIVE_CARD_SETS
            and (include_reserved or not card["raw"].get("isReserved")) and eligible(card)]


def naval_warfare_recipes(catalog, static_order):
    units = board(unrevealed_covert=False)
    friends = board("friendly", unrevealed_covert=False)
    foes = board("enemy", unrevealed_covert=False)
    own_hq_query = query("friendly", "board", kind="hq")
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    navy = "subtype.navy"
    top_navy = condition("any", query=query("friendly", "deck", tag=navy, deck_top_only=True))
    saved = {"kind": "saved"}
    turn = number("turn")
    no = lambda test: condition("not", condition=test)
    both = lambda *tests: condition("and", conditions=list(tests))
    ge = lambda low, high: condition("less_or_equal", left=low, right=high)
    count = lambda q: number("count", query=q)
    card_id = lambda to: number("card_id", target=to)
    hit = lambda to, amount: effect("damage", target=to, amount=amount)
    kill = lambda to: effect("destroy", target=to)
    suppress = lambda to: effect("suppress", target=to)
    retreat = lambda to: effect("retreat", target=to)
    neighbors = lambda to: dict(kind="neighbors", target=to)
    convert = lambda to, card: effect("convert", target=to, card="card_" + card)
    as_card = lambda to, original: effect("convert", target=to, card="", copy_from=original)
    hand_pick = lambda q, *steps: effect("hand_target", query=q, effects=list(steps))
    pick_unit = lambda cost: board("friendly", "hand", max_total_cost=cost, exclude_source=True)
    same_turn = lambda key: equals(memory(key), turn)
    navy_play = subject(query("friendly", "any", tag=navy, exclude_source=True))
    saved_top = {"kind": "id", "value": memory("navy_tagged_card")}
    top_card = target("first", query("friendly", "deck", deck_top_only=True))
    navy_tag = "tag." + navy
    remove_top_navy = [effect("remove_ability", target=saved_top, key=navy_tag), remember("navy_tagged_card", None)]
    update_top_navy = [*remove_top_navy, remember("navy_tagged_card", card_id(top_card)),
                      effect("grant_ability", target=top_card, key=navy_tag, bindings=[])]
    deck_changed = condition("event_side", side="friendly")

    self_targeted = equals(card_id(CHOSEN), card_id(SOURCE))
    yield "unit_buffs", dict(effects=[
        trigger("before_other_played_from_hand", when(both(self_targeted, subject(query("any", "any", kind="order"))),
            *buff(SOURCE, 1, 1)), active_in="board"),
        trigger("before_other_deployment", when(self_targeted, *buff(SOURCE, 1, 1)), active_in="board")])
    yield "unit_sherwood_foresters", deploy(effect("copy_to_owner_deck", target=CHOSEN, count=1),
        required=units, optional=True)
    yield "unit_lovat_scouts", dict(suppression_exceptions=["suppressed"], effects=[
        trigger("enter_play", *update_top_navy, active_in="board"),
        trigger("deck_changed", when(deck_changed, *update_top_navy), active_in="board"),
        trigger("suppressed", *remove_top_navy),
        trigger("leave_board", *remove_top_navy, active_in="any")])
    yield "unit_royal_fusiliers", on("other_played_from_hand", when(subject(query("friendly", "any", kind="order")),
        remember("fusiliers_attack", number("attack", target=SOURCE)),
        effect("set_stat", target=SOURCE, stat="attack", value=number("operation", target=SOURCE)),
        effect("operation_base", target=SOURCE, value=memory("fusiliers_attack"))), active_in="board")
    yield "unit_fokker_finland", deploy(suppress(CHOSEN),
        required=board("enemy", suppressible_only=True, unrevealed_covert=False), optional=True)
    own_hq = query("friendly", "board", kind="hq")
    yield "event_heartland_defense", dict(combat={"countermeasure": True}, effects=[
        trigger("other_damage", when(both(subject(own_hq), ge(1, number("defense", target=SUBJECT)),
            ge(1, number("countermeasure_active", target=SOURCE))),
            effect("trigger_countermeasure", target=SOURCE), create("unit_sissi"),
            *buff(CREATED, number("event_amount"), number("event_amount"))), active_in="hand", turn_side="enemy")])
    yield "unit_light_detachment_15", on("other_played_from_hand", when(both(
        subject(board("any", "board", exclude_source=True)),
        no(ge(number("attack", target=SUBJECT), number("attack", target=SOURCE)))),
        stat("attack", SOURCE, 1)), active_in="board")

    non_french = target("first", query("friendly", "deck", not_faction="France", deck_order=True))
    yield "event_defend_the_empire", deploy(effect("draw_cards", target=non_french, seen=True),
        effect("shuffle_deck", side="friendly"))
    yield "event_sally", deploy(
        when(matching(CHOSEN, board(kind="tank")), effect("pin", target=CHOSEN)),
        when(matching(CHOSEN, board(kind="infantry")), suppress(CHOSEN)),
        when(matching(CHOSEN, board(kind="artillery")), kill(CHOSEN)),
        when(matching(CHOSEN, board(kinds=AIR)), retreat(CHOSEN)), required=board(unrevealed_covert=False, any_of=[
            board(kind="tank", pinnable_only=True), board(kind="infantry", suppressible_only=True),
            board(kind="artillery"), board(kinds=AIR, retreatable_only=True)]))
    shuffle_key = "first_friendly_shuffle_turn"
    for unit, recipient, bonus in (("unit_110e_regiment_motorize", all_units("friendly", exclude_source=True, unrevealed_covert=False), 1),
                                   ("unit_la_division_leclerc", SOURCE, 3)):
        yield unit, on("deck_shuffled", when(both(condition("event_side", side="friendly"), no(same_turn(shuffle_key))),
            remember(shuffle_key, turn), *buff(recipient, bonus, bonus)), active_in="board")

    routed = "unit_routed_troops"
    yield "event_capitulation", deploy(convert(target("all", foes), routed))
    navy_in_deck = query("friendly", "deck", tag=navy, deck_order=True)
    yield "event_fliegerfuhrer_atlantik", deploy(when(ge(2, count(navy_in_deck)),
        effect("move_to_top_of_deck", target=dict(kind="sample", query=navy_in_deck, count=2, skip_single=True)),
        otherwise=[effect("move_to_top_of_deck", target=target("first", navy_in_deck))]))
    yield "event_happy_time", deploy(effect("sabotage_hand", count=3, replacement="card_event_plan"),
        play_requirement=ge(3, count(query("enemy", "hand"))))
    yield "event_old_hares", deploy(effect("temporary", target=CHOSEN, attack=5),
        required=board(kinds=["infantry", "tank"], unrevealed_covert=False))
    tirpitz_rule = lambda enabled: effect("gameplay_rule", side="enemy", restriction="no_deployment", enabled=enabled)
    yield "event_tirpitz", deploy(hit(enemy_hq, 4), tirpitz_rule(True),
        effect("schedule", turns=2, effects=[tirpitz_rule(False)]))
    yield "unit_108_panzergrenadier", deploy(convert(CHOSEN, routed), retreat(CREATED),
        required=board("enemy", max_cost=4, unrevealed_covert=False), optional=True)
    yield "unit_4_fallschirmjager", deploy(hand_pick(pick_unit(2), effect("kredit_cost", target=saved, amount=0, set=True)))
    yield "unit_fw_190_f8", on("end_turn", when(equals(number("played_count", side="enemy", this_turn=True, units_only=True), 0),
        hit(enemy_hq, 4)), active_in="board", turn_side="enemy")
    # GetKardMap enumeration from client build 243, before the cost filter.
    harass_order = read_json(ROOT / "local-data/client_static_order_runtime.json")
    harass_pool = naval_warfare_pool(catalog, harass_order, "card_event_harass",
        lambda card: card["type"] in KINDS - {"order", "hq"})
    yield "event_harass", deploy(effect("return_to_hand", target=CHOSEN),
        when(condition("any", query=board("friendly", kinds=AIR, unrevealed_covert=False)),
            effect("convert_random_same_cost", target=CHOSEN, pool=harass_pool)), required=units)
    for unit, reward in (("unit_2_marine_division", [hit(enemy_hq, 3)]),
                         ("unit_fw189", [create("event_production", "hand")]),
                         ("unit_gifu_regiment", [effect("grant_shock", target=SOURCE), draw()])):
        once = "navy_reward_turn"
        yield unit, dict(effects=[trigger(event, when(both(navy_play, no(same_turn(once))),
            remember(once, turn), *reward), active_in="board")
            for event in ("other_played_from_hand", "countermeasure_triggered")])

    yield "event_air_strips", deploy(create("unit_breda_ba_65", "hand"),
        effect("create_in_deck", side="friendly", card="card_event_rm_roma", count=1))
    expiry = "navy_top_until_turn"
    expired = ge(turn, memory(expiry))
    setup_timed_navy = [remember(expiry, number("add", left=turn, right=2)), *update_top_navy]
    timed_navy_hooks = [
        trigger("deck_changed", when(both(deck_changed, ge(memory(expiry), turn)), *update_top_navy), active_in="discard"),
        trigger("end_turn", when(expired, *remove_top_navy, remember(expiry, None)), active_in="discard", turn_side="friendly")]
    yield "event_rm_roma", dict(targeting=query("enemy", "board", unrevealed_covert=False), effects=[
        trigger("deploy", hit(CHOSEN, 4), *setup_timed_navy), *timed_navy_hooks])
    navy_pool = naval_warfare_pool(catalog, static_order, "card_event_betasom",
                                  lambda card: navy in card["gameplayTags"])
    yield "event_betasom", dict(effects=[trigger("deploy", effect("sample_cards", pool=navy_pool, count=3,
        effects=[effect("create_selected", side="friendly", zone="hand"), *setup_timed_navy])), *timed_navy_hooks])
    yield "event_hmas_warramunga", deploy(hand_pick(query("friendly", "hand", exclude_source=True),
        effect("move_to_left_of_hand", target=saved), when(matching(saved, query("friendly", "hand", faction="Anzac")),
            effect("kredit_cost", target=saved, amount=-1))))
    yield "event_uss_sullivans", deploy(*buff(CHOSEN, 1, 1),
        *buff(target("first", board("friendly", "deck", deck_order=True)), 1, 1), draw(), required=units)
    yield "event_rm_bersaglieri", deploy(effect("for_targets", target=target("random", query("friendly", "deck", min_card_id=100)),
        effects=[effect("draw_cards", target=BOUND), stat("defense", target("first", own_hq), number("kredit_cost", target=BOUND))]))
    yield "unit_1st_san_marco", deploy(when(top_navy, *buff(SOURCE, 2, 2), effect("grant_blitz", target=SOURCE)))
    yield "event_engage_range", dict(targeting=query("enemy", "board", unrevealed_covert=False), effects=[
        trigger("deploy", hit(CHOSEN, 2)),
        trigger("moved_hand_to_deck", convert(SOURCE, "event_engage_close"), active_in="deck")])
    yield "event_orp_general_haller", deploy(convert(dict(kind="neighbors", target=CHOSEN, include_self=True), routed), required=units)
    pilot_steps = [effect("create_selected", side="friendly", zone="hand"),
        effect("kredit_cost", target=CREATED, amount=-1), effect("operation_cost", target=CREATED, amount=-1)]
    pilot_pools = naval_warfare_pool(catalog, static_order, "card_event_pilot_escape",
        lambda card: card["type"] in AIR and card["faction"] in FACTIONS)
    yield "event_pilot_escape", deploy(*(when(condition("main_faction", faction=nation),
        effect("sample_cards", pool=[card for card in pilot_pools if catalog[card]["faction"] == nation],
            count=3, effects=pilot_steps)) for nation in FACTIONS))
    gain = lambda amount: effect("kredits", side="friendly", amount=amount)
    yield "unit_dornier_do_17", on("other_leave_board", when(both(subject(board("any", "any")),
        no(equals(number("event_method"), 1)), no(same_turn("dornier_leave_turn"))),
        remember("dornier_leave_turn", turn), gain(2), draw()), active_in="board")
    yield "unit_heinkel_he_59", on("other_becoming_veteran", when(both(subject(friends), no(same_turn("heinkel_veteran_turn"))),
        remember("heinkel_veteran_turn", turn), gain(1), draw()), active_in="board")
    yield "unit_tupolev_tu_2", on("other_becoming_veteran", when(subject(friends),
        effect("draw_cards", target=target("random", board("friendly", "deck")))), active_in="board")
    top_unit = target("first", board("friendly", "deck", deck_order=True))
    yield "unit_p_38_lightning_home", on("death", stat("attack", top_unit, 3), effect("grant_blitz", target=top_unit))
    position = number("position", target=SOURCE)
    yield "unit_tupolev_tb_3", deploy(create("unit_i_16_ishak", position=number("add", left=position, right=1)),
        create("unit_i_16_ishak", position=position))
    yield "unit_yokosuka_e14y", deploy(forecast_prompt(), combat={"cipher": 2})
    is_vet = equals(number("is_veteran", target=SOURCE), 1)
    pin_marker = "ta_152_pin"
    pin_targets = all_units("any", has_granted_ability=pin_marker)
    yield "unit_fw_190_ta_152", dict(veteran_upgrade="card_unit_fw_190_ta_152_vet", effects=[
        trigger("other_death", when(both(
            equals(number("self_also_destroyed"), 0), equals(number("event_combat_damage"), 1),
            equals(card_id(INSTIGATOR), card_id(SOURCE)), subject(board("any", "any")), no(is_vet)),
            effect("make_veteran", target=SOURCE)), active_in="board", turn_side="friendly"),
        *(trigger(event, when(both(is_vet, subject(foes)), effect("pin", target=SUBJECT),
            effect("grant_ability", target=SUBJECT, key=pin_marker, bindings=[])), active_in="board")
            for event in ("other_after_attack", "other_move_to_frontline", "other_played_from_hand")),
        trigger("end_turn", effect("unpin", target=pin_targets),
            effect("remove_ability", target=pin_targets, key=pin_marker), active_in="any", turn_side="any")])
    yield "unit_fw_190_ta_152_vet", {}
    yield "unit_15th_wolves_regiment", deploy(when(matching(CHOSEN, friends), convert(CHOSEN, routed), draw(2),
        otherwise=[convert(CHOSEN, routed)]), required=units, optional=True)
    yield "unit_3rd_carpathian", deploy(convert(CHOSEN, "unit_iron_division"), required=friends, optional=True)

    def lose_next_turn(amount, *on_play, **targeting):
        return deploy(*on_play, effect("schedule", turns=2, effects=[
            effect("kredits", side="friendly", amount=-amount)]), **targeting)
    yield "event_extended_barrage", lose_next_turn(2, hit(CHOSEN, 6), required=units)
    yield "unit_99th_kholm", lose_next_turn(1)
    last_unit = {"kind": "last_destroyed_unit"}
    has_last_unit = condition("exists", target=last_unit)
    yield "event_honorifics", deploy(as_card(CHOSEN, last_unit), required=friends, play_requirement=has_last_unit)
    yield "unit_kv_85", lose_next_turn(2, when(has_last_unit,
        hand_pick(query("friendly", "hand", exclude_source=True), as_card(saved, last_unit))))
    damaged = count(board(damaged_only=True))
    yield "event_orders_from_above", deploy(when(matching(CHOSEN, friends), *buff(CHOSEN, damaged, damaged),
        otherwise=[hit(CHOSEN, 3)]), required=board(kinds=["infantry", "tank"], unrevealed_covert=False))
    yield "event_rush", deploy(hit(CHOSEN, 1), hit(target("random", foes), 4), required=friends)
    yield "event_surveil", deploy(hand_pick(query("friendly", "hand", exclude_source=True), as_card(saved, CHOSEN)), required=units)
    yield "event_victory_banners", deploy(when(matching(CHOSEN, friends), as_card(target("all", friends), CHOSEN),
        otherwise=[as_card(target("all", foes), CHOSEN)]), required=units)
    yield "unit_220th_rifles", aura(SOURCE, number("multiply", left=2, right=damaged))
    friendly_converter = matching(INSTIGATOR, query("friendly", "any"))
    yield "unit_312th_novgorod", on("other_converted", when(friendly_converter, create("unit_6th_motor_rifles_sov")), active_in="board")
    yield "unit_51st_rifle_brigade", on("other_converted", when(friendly_converter, *buff(SOURCE, 1, 2)), active_in="board")
    whole_deck = query("friendly", "deck", deck_order=True)
    yield "unit_6th_motor_rifles_sov", deploy(draw(),
        convert(dict(kind="sample", query=whole_deck, count=2, direct_stream=True), "unit_6th_motor_rifles_sov"))
    yield "unit_336th_guards_naval", deploy(hand_pick(pick_unit(3),
        effect("mark_hand_seen", target=saved), fresh_copy(saved, "support")))
    yield "unit_676th_regiment", on("damaged", stat("attack", SOURCE, 2),
        effect("grant_shock", target=SOURCE), active_in="board")
    yield "unit_ilyushin_il_2", deploy(hand_pick(pick_unit(3), effect("deploy_from_hand_free", target=saved)))

    add_fighter = when(condition("frontline_has_space"), create("unit_brewster_f2a", "front"),
        otherwise=[create("unit_brewster_f2a")])
    yield "event_air_cover_us", deploy(add_fighter, add_fighter)
    yield "event_uss_yorktown", deploy(*[add_fighter] * 4)
    yield "event_night_patrol", deploy(draw(2), hand_pick(query("friendly", "hand", exclude_source=True),
        effect("hand_to_deck", target=saved)))
    yield "event_semper_fi", deploy(convert(dict(kind="sample",
        query=query("friendly", "deck", deck_order=True, deck_top_limit=8), count=4, direct_stream=True), "unit_22nd_marines"),
        effect("grant_ability", target={"kind": "created_all"}, key=navy_tag, bindings=[]))
    yield "event_strike_group", dict(effects=[
        trigger("drawn", effect("mark_hand_seen", target=SOURCE), effect("draw_cards",
            target=target("random", board("friendly", "deck", kinds=AIR))), active_in="hand"),
        trigger("deploy", *buff(all_units("friendly", kinds=AIR, unrevealed_covert=False), 1, 1))])
    destroy_random = kill(target("random", foes))
    yield "event_uss_arcfish", deploy(destroy_random, when(top_navy, destroy_random))
    friendly_units = target("all", friends)
    yield "event_uss_fitch", deploy(when(top_navy, *buff(friendly_units, 2, 2), otherwise=buff(friendly_units, 1, 1)))
    yield "event_uss_missouri", deploy(effect("capture", target=neighbors(CHOSEN),
        effects=[kill(CHOSEN), retreat(saved)]), required=board(area="front", unrevealed_covert=False))


def homefront_recipes():
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    saved = {"kind": "saved"}
    turn = number("turn")
    units = board(unrevealed_covert=False)
    friends = board("friendly", unrevealed_covert=False)
    friendly_units = target("all", friends)
    own_hand = query("friendly", "hand", exclude_source=True)
    top_unit = target("first", board("friendly", "deck", deck_order=True))
    both = lambda *tests: condition("and", conditions=list(tests))
    no = lambda test: condition("not", condition=test)
    ge = lambda low, high: condition("less_or_equal", left=low, right=high)
    number_on = lambda metric, card: number(metric, target=card)
    keywords = lambda card: number_on("combat_keyword_count", card)
    card_id = lambda card: number_on("card_id", card)
    count = lambda q: number("count", query=q)
    increment = lambda n: number("add", left=n, right=1)
    hit = lambda card, amount: effect("damage", target=card, amount=amount)
    kill = lambda card: effect("destroy", target=card)
    bounce = lambda card: effect("return_to_hand", target=card)
    random_keyword = lambda card: effect("give_random_combat_keyword", target=card)
    shock = lambda card: effect("grant_shock", target=card)
    blitz = lambda card: effect("grant_blitz", target=card)
    add_ambush = lambda card: effect("keyword", target=card, keyword="ambush", enabled=True)
    copy_from = lambda card, model: effect("convert", target=card, card="", copy_from=model)
    grant = lambda card, key, *bindings: effect("grant_ability", target=card, key=key, bindings=list(bindings))
    hand_pick = lambda q, *steps: effect("hand_target", query=q, effects=list(steps))
    after = lambda n, *steps: effect("schedule", turns=n, effects=list(steps))
    develop = lambda *names: effect("select_card", pool=["card_event_" + name for name in names],
        effects=[effect("create_selected", side="friendly", zone="hand")])

    removed_id = "homefront_removed_card"
    removed_side = "homefront_removed_friendly"
    removed_turn = "homefront_removed_turn"
    removed = dict(kind="id", value=memory(removed_id))
    def put_aside():
        return [remember(removed_id, card_id(CHOSEN)), remember(removed_turn, turn),
                when(matching(CHOSEN, friends), remember(removed_side, 1), otherwise=[remember(removed_side, 0)]),
                effect("remove", target=CHOSEN)]
    def copy_to(side, card, zone="support", **options):
        return effect("fresh_copy", side=side, zone=zone, **{"from": card}, **options)
    def return_removed(copies=1, to_hand=False):
        steps = lambda side: [copy_to(side, removed) for _ in range(copies)] + ([bounce(CREATED)] if to_hand else [])
        return when(condition("exists", target=removed),
            when(equals(memory(removed_side), 1), *steps("friendly"), otherwise=steps("enemy")),
            remember(removed_id, None), remember(removed_side, None), remember(removed_turn, None))

    adj_ground = all_units(kinds=GROUND, adjacent_to=SOURCE, unrevealed_covert=False)
    yield "unit_britain_25_pounder_home", on("start_turn", *buff(SOURCE, 1, 1), *buff(adj_ground, 1, 1),
        active_in="board", turn_side="friendly")
    yield "unit_hampshire_regiment", deploy(develop("convoy_175", "fortification", "desert_rats"))
    yield "unit_kings_african_rifles", deploy(hand_pick(board("friendly", "hand", exclude_source=True),
        when(matching(saved, board("friendly", "hand", bond=True)), *buff(saved, 3, 3),
            otherwise=[*buff(saved, 1, 1), effect("set_bond", target=saved, enabled=True)])))
    for unit, reward in (("unit_london_irish_rifles", [hit(enemy_hq, 1)]), ("unit_the_bleeders", buff(SOURCE, 1, 1))):
        yield unit, on("other_played_from_hand", when(subject(query("friendly", "any", bond=True)), *reward), active_in="board")
    previous_british_infantry = ge(1, number("played_count", side="friendly", kind="infantry", faction="Britain", turn_offset=-2))
    yield "unit_the_polar_bears", deploy(when(previous_british_infantry, *buff(SOURCE, 1, 1)))
    yield "unit_valentine_mk_ii", deploy(when(previous_british_infantry, blitz(SOURCE)))

    every_keyword = keywords(SUBJECT)
    yield "unit_coastal_battalion_7", on("other_played_from_hand", when(subject(friends),
        *buff(SUBJECT, every_keyword, every_keyword)), active_in="board")
    friendly_attacker = matching(INSTIGATOR, board("friendly", min_combat_keywords=2))
    yield "unit_infantry_regiment_25", dict(effects=[
        trigger("before_attack", when(ge(2, keywords(SOURCE)), stat("defense", own_hq, 2)), active_in="board"),
        trigger("other_before_attack", when(friendly_attacker, stat("defense", own_hq, 2)), active_in="board"),
    ])
    yield "unit_white_guard", dict(combat={"lethal": True})
    discard_enemy = effect("discard_random", side="enemy", count=1)
    decoy_targeted = both(equals(card_id(CHOSEN), card_id(SOURCE)), subject(query("enemy", "any")))
    decoy_attacked = both(equals(card_id(CHOSEN), card_id(SOURCE)), matching(INSTIGATOR, board("enemy")))
    yield "event_decoy_tactics", deploy(add_ambush(CHOSEN), shock(CHOSEN), grant(CHOSEN, "decoy_tactics",
        trigger("before_other_played_from_hand", when(decoy_targeted, discard_enemy), active_in="board"),
        trigger("other_before_attack", when(decoy_attacked, discard_enemy), active_in="board")), required=units)

    yield "event_maginot_line", deploy(*buff(CHOSEN, 3, 4), grant(CHOSEN, "cantRetreat"), grant(CHOSEN, "cantBeSuppressed"),
        required=board(kinds=GROUND, unrevealed_covert=False))
    yield "event_national_resistance_council", deploy(effect("pin", target=CHOSEN), hit(enemy_hq, 1),
        effect("create_in_deck", side="enemy", card="card_event_resistance_new", count=1, random_position=True), required=units)
    resistance_played = subject(query("enemy", "any", card="card_event_resistance_new"))
    yield "unit_1er_bcp", on("other_played_from_hand", when(resistance_played, draw()), active_in="board")
    yield "unit_27e_dia", dict(**on("other_played_from_hand", when(resistance_played, hit(enemy_hq, 2)), active_in="board"), combat={"alpine": True})

    german = board("friendly", faction="Germany", unrevealed_covert=False)
    sent_home = lambda card: matching(card, query("any", "hand"))
    turn_four = no(both(no(equals(turn, 7)), no(equals(turn, 8))))
    yield "event_front_and_homeland", dict(effects=[
        trigger("deploy", effect("kredit_cost", target=target("all", query("friendly", "deck", faction="Germany", even_cost=False)), amount=-1)),
        trigger("start_turn", when(turn_four, effect("draw_cards", target=SOURCE, seen=True)), active_in="deck", turn_side="friendly")])
    yield "event_kettenkrad_home", deploy(bounce(CHOSEN),
        stat("attack", all_units("friendly", "any", faction="Germany"), 1), required=friends)
    yield "event_minor_nation_conquest", deploy(draw(number("distinct_kinds", side="friendly", include_tanks=True)))
    def night_respawn(zone):
        return when(matching(CHOSEN, friends), effect("remove", target=CHOSEN),
            copy_to("friendly", CHOSEN, zone, give_blitz=True), shock(CREATED), remember(removed_id, card_id(CREATED)),
            otherwise=[effect("remove", target=CHOSEN), copy_to("enemy", CHOSEN, zone, give_blitz=True),
                       shock(CREATED), remember(removed_id, card_id(CREATED))])
    yield "event_night_attack", dict(targeting=units, effects=[
        trigger("deploy", when(matching(CHOSEN, board(area="front")), night_respawn("front"), otherwise=[night_respawn("support")])),
        trigger("end_turn", bounce(removed), remember(removed_id, None), active_in="discard", turn_side="any")])
    yield "event_second_front", dict(targeting=board(faction="Germany", kinds=GROUND, unrevealed_covert=False), effects=[
        trigger("deploy", *put_aside()),
        trigger("end_turn", when(ge(increment(memory(removed_turn)), turn), return_removed(2)), active_in="discard", turn_side="enemy")])
    yield "event_tactical_retreat", deploy(effect("retreat", target=CHOSEN), fresh_copy(CHOSEN),
        required=board("friendly", faction="Germany", max_total_cost=4, retreatable_only=True, unrevealed_covert=False))
    yield "unit_169_grenadiers", on("other_played_from_hand", when(subject(query("enemy", "any", kind="order")),
        discard_enemy), active_in="board")
    yield "unit_18_infantry_regiment", deploy(effect("advance_units", target=SOURCE, forced=True))
    new_german_unit = subject(board("friendly", "hand", faction="Germany", min_cost=2))
    yield "unit_27_fusiliers", dict(effects=[trigger(event, when(new_german_unit,
        effect("kredit_cost", target=SUBJECT, amount=-1)), active_in="board")
        for event in ("other_reset", "other_drawn", "other_spawn_hand")])
    yield "unit_36_kradschutzen", on("other_move_to_frontline", when(subject(german), stat("attack", SUBJECT, 1),
        effect("operation_cost", target=SUBJECT, amount=-1)), active_in="board")
    yield "unit_40_panzergrenadier", deploy(when(matching(CHOSEN, friends), bounce(CHOSEN), draw(),
        otherwise=[bounce(CHOSEN)]), required=units, optional=True)
    yield "unit_43_infantry_regiment", on("end_turn", effect("draw_cards",
        target=target("first", query("friendly", "deck", deck_top_only=True, even_cost=True))), active_in="board")
    yield "unit_74_panzergrenadier", deploy(bounce(CHOSEN), when(sent_home(CHOSEN), *buff(SOURCE, 1, 1)), required=friends, optional=True)
    yield "unit_92_infantry_regiment", deploy(develop("blitzkrieg", "sky_barons", "tactical_strike"))
    yield "unit_ace_of_spades", dict(targeting=query("enemy", "board", unrevealed_covert=False), targeting_optional=True,
        veteran_upgrade="card_unit_ace_of_spades_vet", effects=[
            trigger("deploy", hit(CHOSEN, 3)), trigger("start_turn", when(equals(number_on("is_veteran", SOURCE), 1),
                bounce(all_units(exclude_source=True, unrevealed_covert=False, min_defense_expr=1)),
                bounce(SOURCE),
                otherwise=[effect("make_veteran", target=SOURCE)]), active_in="board")])

    for unit in ("unit_5th_bersaglieri", "unit_9th_bersaglieri"):
        yield unit, on("death", effect("create_in_deck", card="card_unit_18th_bersaglieri", side="friendly", count=1, shuffle=True))
    yield "unit_18th_bersaglieri", deploy(effect("create_in_deck", card="card_unit_9th_bersaglieri", side="friendly", count=1, shuffle=True))
    entered_friendly = subject(friends)
    yield "unit_caproni_ca_133", dict(effects=[trigger(event, when(subject(board("friendly")), stat("defense", own_hq, 2)), active_in="board")
        for event in ("other_enter_play", "other_covert_played_from_hand", "other_covert_spawned")])

    yield "event_drive_into_the_sea", dict(targeting=units, effects=[trigger("deploy", *put_aside()),
        trigger("start_turn", return_removed(to_hand=True), active_in="discard", turn_side="friendly")])
    yield "event_volunteer_corps_home", dict(targeting=units, effects=[trigger("deploy", *put_aside()),
        trigger("end_turn", return_removed(), active_in="discard", turn_side="any")])
    japan_cards = target("all", query("friendly", "deck", faction="Japan"))
    yield "event_way_of_subjects", deploy(effect("set_bond", target=japan_cards, enabled=True),
        grant(japan_cards, "way_of_subjects_defense", trigger("deploy", stat("defense", own_hq, 1))))
    yield "unit_151st_infantry_regiment", deploy(develop("amphibious_assault", "rising_sun", "for_prosperety"))
    yield "unit_73rd_infantry_regiment", deploy(effect("trigger_destruction", target=dict(kind="friendly_units_destroyed_since",
        turn=number("subtract", left=turn, right=2))))
    living_leave = both(subject(board("any", "any")), no(equals(number("event_method"), 1)))
    yield "unit_kanazawa_regiment", on("other_leave_board", when(living_leave, hit(enemy_hq, 2),
        stat("defense", own_hq, 2)), active_in="board")
    yield "unit_oita_regiment", on("destruction_triggered", *buff(SOURCE, 1, 1), active_in="board")
    yield "unit_sapporo_regiment", on("other_leave_board", when(living_leave, *buff(SOURCE, 1, 1), random_keyword(SOURCE)), active_in="board")

    exiled_until = "exiled_forces_end_turn"
    yield "event_exiled_forces", deploy(fresh_copy(CHOSEN, "support"),
        effect("memory", target=CREATED, key=exiled_until, value=number("add", left=turn, right=3)),
        grant(CREATED, "exiled_forces_expire", trigger("end_turn", when(ge(memory(exiled_until), turn), kill(SOURCE)),
            active_in="board", turn_side="any")), required=units)
    yield "unit_5th_wilno_regiment", deploy(copy_from(SOURCE, CHOSEN), required=board(exclude_source=True, unrevealed_covert=False), optional=True)

    enhanced = board("friendly", min_combat_keywords=2, unrevealed_covert=False)
    yield "event_aid_to_the_front", deploy(*buff(CHOSEN, 2, 2), required=board(min_combat_keywords=2, unrevealed_covert=False))
    yield "event_exposed", deploy(hit(CHOSEN, 5), required=board(max_combat_keywords=0, unrevealed_covert=False),
        combat={"discount_friendly_faction": "USA"})
    yield "event_forged_in_fire", deploy(random_keyword(CHOSEN),
        when(ge(2, keywords(CHOSEN)), draw()), required=units)
    from_deck = target("first", board("friendly", "deck", faction="Soviet", has_destruction=True, deck_order=True))
    yield "event_motherland_calls", deploy(effect("for_targets", target=from_deck, effects=[
        fresh_copy(BOUND, "support", give_blitz=True),
        effect("discard_deck_cards", target=BOUND),
        grant(CREATED, "motherland_calls_expire", trigger("end_turn", kill(SOURCE), active_in="board"))]))
    yield "event_the_peoples_army", deploy(
        *[when(ge(count(query("friendly", "support")), 4), create("unit_light_infantry", give_blitz=True)) for _ in range(4)],
        *[when(ge(count(query("friendly", "hand")), 8), create("unit_light_infantry", "hand"), blitz(CREATED)) for _ in range(9)])
    yield "unit_132nd_omsk", deploy(*buff(SOURCE, count(enhanced), count(enhanced)))
    yield "unit_178th_guard_rifles", on("death", create("unit_89th_infantry"))
    allies = board("friendly", any_of=[board(faction="Britain"), board(faction="USA")], unrevealed_covert=False)
    yield "unit_199th_rifle_regiment", on("other_enter_play", when(subject(allies), *buff(SOURCE, 1, 1)), active_in="board")
    yield "unit_289th_gatchina", on("death", effect("capture",
        target=target("first", query("friendly", "deck", deck_order=True)),
        # A full hand discards the drawn card, but its cost still counts for the HQ.
        effects=[draw(), effect("for_targets", target=saved, effects=[
            stat("defense", own_hq, number_on("total_kredit_cost", BOUND))])]))
    yield "unit_44th_silesia", deploy(draw(count(enhanced)))
    yield "unit_55th_rifles", on("death", when(equals(number("active_side", side="friendly"), 1),
        after(2, effect("kredits", side="friendly", amount=3)), otherwise=[after(1, effect("kredits", side="friendly", amount=3))]))
    yield "unit_573rd_rifles", on("death", create("unit_16th_rifles"), create("unit_16th_rifles"))
    yield "unit_740th_rifle_regiment", deploy(develop("arctic_convoy", "burning_sky", "the_hammer"))
    yield "unit_77th_guards", on("other_enter_play", when(entered_friendly, random_keyword(SUBJECT)), active_in="board")
    yield "unit_iosef_stalin_ii_1944", on("death", create("unit_42nd_rifles"), effect("grant_guard", target=CREATED),
        create("unit_42nd_rifles"), shock(CREATED))
    yield "unit_kv_1s", aura(all_units("friendly", exclude_source=True, unrevealed_covert=False), keywords(BOUND), attack_per_target=True)
    soviet_destructions = target("all", board("friendly", faction="Soviet", has_destruction=True, exclude_source=True, unrevealed_covert=False))
    yield "event_persian_corridor", deploy(grant(CHOSEN, "persian_corridor_destruction",
        trigger("death", effect("trigger_destruction", target=soviet_destructions))), required=allies)

    first_option = equals(number("choose_one"), 0)
    yield "event_rationing", deploy(when(first_option,
        effect("set_bond", target=target("all", query("friendly", "hand", bond=True)), enabled=False),
        otherwise=[stat("defense", own_hq, 4)]), choose_one_count=2)
    yield "event_spars", deploy(when(first_option, effect("draw_cards", target=top_unit),
        otherwise=[add_ambush(top_unit), shock(top_unit)]), choose_one_count=2)
    rank_key = "surging_power_rank"
    yield "event_surging_power", deploy(remember(rank_key, 0),
        effect("for_each", query=board("friendly", "deck", deck_order=True, limit=4), effects=[
            remember(rank_key, increment(memory(rank_key))), *buff(BOUND, memory(rank_key), memory(rank_key))]),
        remember(rank_key, None))
    yield "event_swift_response", dict(combat={"countermeasure": True}, effects=[
        trigger("other_death", when(both(subject(board("friendly", "any")),
            ge(1, number_on("countermeasure_active", SOURCE))), effect("trigger_countermeasure", target=SOURCE),
            *buff(friendly_units, 1, 1), shock(friendly_units)), active_in="hand", turn_side="enemy")])
    other_nations = count(board("friendly", different_faction_from=BOUND, unrevealed_covert=False))
    yield "event_the_big_three", deploy(effect("for_each", query=friends, effects=buff(BOUND, other_nations, other_nations)))
    yield "event_victory_garden", deploy(grant(all_units("friendly", "deck", faction="USA"), "victory_garden_destruction",
        trigger("death", *buff(top_unit, 1, 1))))
    frontline = board("any", "front")
    yield "unit_15th_engineers", deploy(remember("engineers_front_count", count(frontline)),
        effect("for_each", query=frontline, effects=[effect("extra_slot", side="friendly", gain=True)]),
        stat("attack", friendly_units, memory("engineers_front_count")), remember("engineers_front_count", None))
    strength = number_on("attack", SOURCE)
    yield "unit_1st_florida", on("death", effect("bind", target=target("random", board("friendly", exclude_source=True, unrevealed_covert=False)),
        effects=buff(BOUND, strength, strength)))
    yield "unit_41st_infantry_regiment", deploy(develop("death_from_above", "unity_is_strength", "we_can_do_it"))


def oceania_storm_recipes():
    friends = board("friendly", unrevealed_covert=False)
    enemies = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    first_choice = equals(number("choose_one"), 0)
    count = lambda q: number("count", query=q)
    op_cost = lambda to: number("operation", target=to)
    change_operation = lambda to, amount, temporary=False: effect("operation_cost", target=to, amount=amount, temporary=temporary)
    hit = lambda to, amount: effect("damage", target=to, amount=amount)
    played_at_edge = lambda to=SOURCE, right=False: equals(number("played_hand_edge", target=to, right=right), 1)
    is_veteran = equals(number("is_veteran", target=SOURCE), 1)
    not_veteran = condition("not", condition=is_veteran)
    def seen_in_hand(name):
        return [create(name, "hand"), effect("mark_hand_seen", target=CREATED)]

    yield "event_quinine", deploy(*buff(CHOSEN, 1, 2), change_operation(CHOSEN, -1), required=board(kind="infantry", unrevealed_covert=False))
    yield "unit_116th_infantry_regiment", deploy(when(condition("exists", target=CHOSEN), *buff(CHOSEN, 5, 5),
        *(step for area in ("hand", "deck") for step in buff(all_units("friendly", area, same_definition_as=CHOSEN), 5, 5))),
        required=board("friendly", kind="infantry", unrevealed_covert=False), optional=True)
    yield "event_usaaf", deploy(*(effect("draw_cards", target=target("random", board("friendly", "deck", faction="USA", kind=kind)))
                                  for kind in ("bomber", "fighter")))
    yield "event_us_weather_bureau", deploy(when(first_choice, forecast_prompt(), otherwise=[draw()]), choose_one_count=2)
    yield "event_cruiser_scouts", deploy(effect("pin", target=CHOSEN), forecast_prompt(),
        required=units, combat={"cipher": 3})
    free_support_slots = number("subtract", left=5, right=count(board("friendly", "support")))
    yield "event_parachute_assault", deploy(effect("repeat", count=free_support_slots, effects=[
        create("unit_506th_airborne", give_blitz=True), effect("grant_shock", target=CREATED)]))
    neutral_played = subject(query("friendly", "any", faction="Neutral"))
    yield "unit_the_biscuit_boys", on("other_played_from_hand", when(neutral_played, stat("defense", own_hq, 1)), active_in="board")
    holy_turn = "holy_boys_turn"
    yield "unit_the_holy_boys", on("other_played_from_hand", when(neutral_played,
        when(condition("not", condition=equals(memory(holy_turn), number("turn"))),
             remember(holy_turn, number("turn")), *buff(target("all", friends), 1, 1))), active_in="board")
    yield "unit_maori_battalion", on("other_becoming_veteran", when(subject(query("friendly", "any")),
        *buff(SOURCE, 2, 2)), active_in="board")
    yield "unit_2_2nd_pioneers", on("other_forecasted", when(subject(query("friendly", "any")),
        *buff(all_units("friendly", exclude_source=True, unrevealed_covert=False), 1, 1)), active_in="board")
    yield "event_the_double_sunrise", deploy(*(
        effect("bind", target=target("random", q), effects=buff(BOUND, 2, 1))
        for q in (friends, board("friendly", "hand"))))
    yield "event_z_special_unit", deploy(hit(CHOSEN, 4), when(played_at_edge(), stat("defense", own_hq, 5)), required=units)
    yield "event_task_force_44", deploy(forecast_prompt(), when(played_at_edge(), hit(CHOSEN, 3), otherwise=[hit(CHOSEN, 2)]), required=units)
    yield "event_repel_the_attack", deploy(effect("retreat", target=target("all", enemies)),
        when(condition("not", condition=played_at_edge(right=True)), effect("force_end_turn")))
    remaining_hand = query("friendly", "hand", exclude_source=True)
    yield "event_forward_base_anzac", deploy(effect("bind", target=target("first", remaining_hand), effects=[
        hit(CHOSEN, number("total_kredit_cost", target=BOUND)), effect("discard_cards", target=BOUND)]),
        required=units | {"hand_required": remaining_hand})
    yield "unit_14th_brigade_nz", deploy(when(played_at_edge(), effect("extra_slot", side="friendly", gain=True)))
    yield "unit_17th_infantry_brigade", deploy(when(condition("exists", target=CHOSEN), hit(CHOSEN, 2),
        when(played_at_edge(), draw())), required=units, optional=True)
    yield "unit_anzac_hurricane_ii_c_trop", deploy(when(played_at_edge(right=True), *buff(SOURCE, 1, 1), effect("grant_blitz", target=SOURCE)))
    yield "unit_27th_mg_battalion", on("other_played_from_hand", when(subject(board("friendly")),
        when(played_at_edge(SUBJECT), effect("grant_blitz", target=SUBJECT)),
        when(played_at_edge(SUBJECT, right=True), effect("grant_shock", target=SUBJECT))), active_in="board")
    yield "unit_6th_brigade_nz", dict(veteran_upgrade="card_unit_6th_brigade_nz_vet", effects=[
        trigger("deploy", when(played_at_edge(right=True), effect("make_veteran", target=SOURCE))),
        trigger("other_becoming_veteran", when(is_veteran, when(subject(query("friendly", "any")),
            hit(target("random", query("enemy", "board", unrevealed_covert=False)), 1))), active_in="board")])
    yield "unit_6th_brigade_nz_vet", {}
    rain_or_storm = subject(query("friendly", "any", any_of=[query("friendly", "any", tag="subtype." + tag)
        for tag in ("rain", "storm")]))
    yield "unit_16th_infantry_brigade", dict(veteran_upgrade="card_unit_16th_infantry_brigade_vet", effects=[
        trigger("other_played_from_hand", when(rain_or_storm,
            when(is_veteran, *buff(target("all", friends), 2, 2), otherwise=[effect("make_veteran", target=SOURCE)])), active_in="board")])
    yield "unit_16th_infantry_brigade_vet", {}

    yield "unit_3rd_morskoi_pekhoty", deploy(create("unit_light_infantry"), *seen_in_hand("event_blast"))
    yield "event_rasputitsa", deploy(effect("for_each", query=units, effects=[
        when(condition("less_or_equal", left=1, right=op_cost(BOUND)), hit(BOUND, op_cost(BOUND)))]))
    yield "event_irregular_recruits", deploy(effect("repeat", count=2, effects=[effect("random_branch", branches=[
        [create("event_blast", "hand")], [create("unit_light_infantry", "hand")]])]))
    yield "event_form_battle_line", deploy(when(first_choice,
        effect("repeat", count=3, effects=[create("unit_light_infantry", give_blitz=True)]), otherwise=[
            effect("repeat", count=3, effects=[create("unit_light_infantry"), *buff(CREATED, 1, 1)])]), choose_one_count=2)
    reward_turn = "do_or_die_turn"
    yield "event_do_or_die", dict(effects=[trigger("deploy", remember(reward_turn, number("turn"))),
        trigger("other_death", when(equals(memory(reward_turn), number("turn")),
            when(subject(board("friendly", "any")), *seen_in_hand("event_blast"), *seen_in_hand("event_production"))), active_in="discard")])
    yield "unit_102_rifles", dict(veteran_upgrade="card_unit_102_rifles_vet", effects=[
        trigger("start_turn", effect("make_veteran", target=SOURCE), active_in="board", turn_side="friendly"),
        trigger("becoming_veteran", create("event_the_hammer", "hand")),
        trigger("death", when(equals(number("is_veteran", target=SOURCE), 0), draw()))])
    yield "unit_102_rifles_vet", {}
    veteran_count = "216th_guards_turns"
    veteran_reward = all_units("friendly", exclude_source=True, unrevealed_covert=False)
    yield "unit_216th_guards", dict(veteran_upgrade="card_unit_216th_guards_vet", effects=[
        trigger("start_turn", when(not_veteran, hit(own_hq, 2), draw(),
            when(equals(memory(veteran_count), 1), effect("make_veteran", target=SOURCE),
                otherwise=[remember(veteran_count, 1)])), active_in="board", turn_side="friendly"),
        trigger("becoming_veteran", stat("defense", veteran_reward, 3), stat("defense", own_hq, 3)),
        trigger("reset", remember(veteran_count, None))])
    yield "unit_216th_guards_vet", {}
    yield "unit_1081th_smolensk", on("other_played_from_hand", when(subject(query("friendly", "any", card="card_event_blast")),
        effect("repeat", count=2, effects=[hit(target("random", query("enemy", "board", unrevealed_covert=False)), 1)])), active_in="board")

    yield "unit_2e_zouaves", on("move_to_frontline", *buff(SOURCE, 2, 2))
    yield "event_rally_caledonia", deploy(create("unit_routed_troops", give_blitz=True),
        *buff(CREATED, count(enemies), count(enemies)))
    yield "unit_routed_troops", {}
    landing_turn = "provence_landing_turn"
    yield "event_provence_landing", dict(effects=[trigger("deploy", remember(landing_turn, number("turn"))),
        trigger("other_played_from_hand", when(equals(memory(landing_turn), number("turn")),
            when(subject(board("friendly", "support")), effect("advance_units", target=SUBJECT, forced=True))), active_in="discard")])
    yield "unit_28th_infantry_regiment", on("survived_combat", *buff(SOURCE, 1, 1))
    yield "event_salpa_line", deploy(create("unit_sissi"), stat("defense", all_units("friendly", card="card_unit_sissi", unrevealed_covert=False), 3))
    yield "unit_6th_infantry_brigade", deploy(change_operation(SOURCE,
        number("multiply", left=-1, right=op_cost(SOURCE)), temporary=True))
    yield "unit_katzmann", on("other_played_from_hand", when(subject(query("friendly", "any", exclude_source=True)),
        change_operation(SOURCE, 1, temporary=True)), active_in="board")
    german_unit = subject(board("friendly", "any", faction="Germany"))
    another_german_unit = subject(board("friendly", "any", faction="Germany", exclude_source=True))
    yield "unit_30_infantry_regiment", dict(effects=[
        *(trigger(event, when(german_unit, change_operation(SOURCE, -1)), active_in="board")
          for event in ("other_move_to_frontline", "other_after_attack")),
        *(trigger(event, change_operation(SOURCE, -1), active_in="board") for event in ("move_to_frontline", "after_attack"))])
    yield "unit_3_panzergrenadier", dict(effects=[trigger(event, when(another_german_unit, *buff(SOURCE, 1, 1)), active_in="board")
        for event in ("other_move_to_frontline", "other_after_attack")])
    yield "unit_4th_alpini_regiment", deploy(effect("create_in_deck", card="card_unit_4th_alpini_regiment", side="friendly",
        count=number("divide", left=count(query("friendly", "deck")), right=10), shuffle=True), combat={"alpine": True})
    yield "unit_102_grenadier", dict(veteran_upgrade="card_unit_102_grenadier_vet", effects=[
        trigger(event, effect("make_veteran", target=SOURCE), active_in="board") for event in ("move_to_frontline", "after_attack")])
    yield "unit_102_grenadier_vet", {}
    lose_slot = effect("extra_slot", side="friendly", gain=False)
    yield "event_shinyo_motorboats", deploy(lose_slot,
        hit(CHOSEN, number("add", left=number("total_slots_lost", side="friendly"), right=1)), required=units)
    yield "event_special_attack", deploy(lose_slot, effect("grant_ability", target=target("all", friends), key="destruction", bindings=[
        trigger("death", hit(enemy_hq, 1), effect("extra_slot", side="friendly", gain=True))]))
    friendly_air = all_units("friendly", kinds=AIR, unrevealed_covert=False)
    sunny_played = number("add", left=number("played_count", side="friendly", this_turn=True, tag="subtype.sunny"),
        right=number("played_count", side="enemy", this_turn=True, tag="subtype.sunny"))
    yield "event_out_of_the_sun", deploy(change_operation(friendly_air, -1),
        when(condition("less_or_equal", left=1, right=sunny_played), stat("attack", friendly_air, 2)))

    # These Blueprints distinguish the drawn instance from other copies of its definition.
    with_card = lambda to, *steps: effect("bind", target=to, effects=list(steps))
    draw_card = lambda to: effect("draw_cards", target=to)
    generated_card = query("friendly", "any", started_in_deck=False)
    original_card = query("friendly", "any", started_in_deck=True)
    cheapest_order = target("first", query("friendly", "deck", kind="order", extreme_cost="cheapest", deck_order=True, countermeasure=False))
    done = "west_africa_draw_done"
    yield "unit_2nd_west_africa", deploy(remember(done, 0), effect("repeat", count=9, effects=[
        when(equals(memory(done), 0), with_card(cheapest_order, draw_card(BOUND),
            when(matching(BOUND, original_card), remember(done, 1))))]), remember(done, None))
    yield "unit_46th_indian_brigade", deploy(with_card(target("random", query("friendly", "deck", started_in_deck=False, deck_order=True)),
        draw_card(BOUND), *buff(SOURCE, 1, 1), effect("grant_blitz", target=SOURCE)))
    costliest_card = target("random", query("friendly", "deck", extreme_cost="costliest", deck_order=True))
    yield "event_regia_marina", deploy(with_card(costliest_card, draw_card(BOUND),
        when(matching(BOUND, generated_card), draw_card(costliest_card))))
    yield "unit_the_tigers", dict(effects=[trigger(event, when(subject(generated_card), *buff(SOURCE, 1, 1)), active_in="board")
        for event in ("other_played_from_hand", "countermeasure_triggered")])
    yield "unit_93rd_messina", dict(combat={"discounts_generated_units": True})

    operation_kredits = number("operation_kredits", side="friendly")
    yield "event_claim_objective", deploy(stat("attack", target("all", friends), operation_kredits))
    yield "event_sustained_pressure", deploy(hit(CHOSEN, operation_kredits), required=units)
    recon_discount = number("maximum", left=0, right=number("subtract", left=4, right=number("played_kredit_cost", target=SOURCE)))
    top = target("first", query("friendly", "deck", deck_order=True))
    yield "event_detailed_recon", deploy(with_card(top, draw_card(BOUND), effect("kredit_cost", target=BOUND,
        amount=number("multiply", left=-1, right=recon_discount))), combat={"discount_by_operation_kredits": True})
    spent = number("event_amount")
    yield "unit_blue_legion", on("operation_completed", when(subject(friends), *buff(SUBJECT, spent, spent)), active_in="board")
    op_count = "landwehr_operations"
    yield "unit_182_landwehr", dict(veteran_upgrade="card_unit_182_landwehr_vet", effects=[
        trigger("operation_paid", when(subject(board("friendly", "any")),
            when(is_veteran, effect("kredits", side="friendly", amount=spent), otherwise=[
                remember(op_count, number("add", left=memory(op_count), right=1)),
                when(equals(memory(op_count), 3), effect("make_veteran", target=SOURCE))])), active_in="board"),
        *(trigger(event, remember(op_count, None)) for event in ("reset", "suppressed"))])
    yield "unit_182_landwehr_vet", {}
    yield "unit_windhund_division", on("after_attack", when(condition("not", condition=subject(query("enemy", "board"))),
        effect("reset_operations", target=SOURCE)), active_in="board")
    yield "event_german_counterattack", deploy(*buff(all_units("friendly", veteran=True, unrevealed_covert=False), 2, 2),
        effect("for_each", query=friends, effects=[effect("fight_as", dealer=BOUND, target=target("random", enemies))]))
    yield "event_surprise_engagement", deploy(effect("destroy", target=target("random", enemies)),
        draw_card(target("first", board("friendly", "deck", deck_order=True))), combat={"discount_after_rain": True})
    yield "event_guerilla_warfare_school", deploy(effect("retreat", target=target("random", board("enemy", retreatable_only=True, unrevealed_covert=False))),
        combat={"discount_rightmost_hand": True})
    yield "unit_coastwatchers", deploy(forecast_prompt(), combat={"discounts_weather": True})
    yield "unit_238th_regiment", dict(combat={"damage_factor": number("if_less", left=number("slots", side="friendly"), right=4, yes=2, no=1)})
    yield "unit_stz_5_katyusha", on("damage", when(equals(number("event_combat_damage"), 1),
        when(subject(board("enemy", "any")), effect("repeat", count=spent, effects=seen_in_hand("event_blast")))), active_in="board")
    yield "unit_909th_roslavl", aura(all_units("friendly", kind="infantry", unrevealed_covert=False), 0, blitz=True)
    yield "unit_flaming_matilda_anzac", dict(**aura(all_units("friendly", left_of="source", unrevealed_covert=False), 2),
        combat={"damage_bonus": [dict(kinds=["infantry", "hq"], factor=2)]})
    yield "unit_raaf_walrus", dict(**aura(all_units("friendly", left_of="source", unrevealed_covert=False), 0, operation=-1, veteran_only=True),
        veteran_upgrade="card_unit_raaf_walrus_vet", effects=[trigger("deploy", forecast_prompt()),
            trigger("end_turn", when(not_veteran, effect("make_veteran", target=SOURCE)), active_in="board", turn_side="friendly")])
    yield "unit_raaf_walrus_vet", {}
    copy_position = number("add", left=number("position", target=own_hq), right=1)
    targeted = equals(number("card_id", target=CHOSEN), number("card_id", target=SOURCE))
    yield "unit_75th_rifle_regiment", dict(effects=[
        trigger(event, when(subject(q), when(condition("exists", target=CHOSEN), when(targeted,
            create("unit_75th_rifle_regiment", position=copy_position)))), active_in="board")
        for event, q in (("before_other_deployment", board("enemy", "any")),
                         ("before_other_played_from_hand", query("enemy", "any", kind="order")))])
    yield "unit_royal_sussex_regiment", dict(combat={"boosts_blast_damage": True}, effects=[
        trigger("other_played_from_hand", when(subject(query("friendly", "any", card="card_event_" + card)), reward), active_in="board")
        for card, reward in (("plan", draw()), ("production", effect("kredits", side="friendly", amount=1)))])
    yield "unit_162nd_regiment", dict(combat={"caps_infantry_combat_damage": True}, effects=[
        trigger("other_played_from_hand", when(subject(query("friendly", "any", tag="subtype.rain")),
            heal(all_units("friendly", kind="infantry", unrevealed_covert=False))), active_in="board")])
    yield "unit_uusimaa_regiment", dict(combat={"boosts_sissi_hq_damage": True}, effects=[
        trigger("end_turn", when(matching(SOURCE, board("friendly", "front")), create("unit_sissi", "front"),
            otherwise=[create("unit_sissi")]), active_in="board", turn_side="friendly")])
    yield "unit_14_panzergrenadier", dict(veteran_upgrade="card_unit_14_panzergrenadier_vet",
        combat={"veteran_allows_pinned_operations": True}, effects=[
        trigger("other_played_from_hand", when(subject(board("friendly", kind="tank")), effect("make_veteran", target=SOURCE)), active_in="board")])
    yield "unit_14_panzergrenadier_vet", {}
    kills = board("enemy", "any", destroyed_on_turn=number("turn"), destroyed_by_source=True)
    yield "unit_641st_rifles", dict(veteran_upgrade="card_unit_641st_rifles_vet", effects=[
        trigger("start_turn", when(matching(SOURCE, board("friendly", damaged_only=True)), effect("make_veteran", target=SOURCE)),
            active_in="board", turn_side="friendly"),
        trigger("death", when(is_veteran, when(condition("any", query=kills), draw())))])
    yield "unit_641st_rifles_vet", {}
    independent = board("friendly", card="card_unit_38th_independent")
    suppress_copies = when(condition("less_or_equal", left=4, right=count(independent)),
        effect("suppress", target=target("all", independent | {"suppressed": False})))
    yield "unit_38th_independent", dict(combat={"cannot_move": True, "cannot_attack": True}, effects=[
        trigger("enter_play", suppress_copies, active_in="board"),
        trigger("extra_slot", when(condition("event_side", side="friendly"), when(equals(spent, -1),
            create("unit_38th_independent"), suppress_copies)), active_in="board")])
    own_hand = query("friendly", "hand")
    promote_empty = when(not_veteran, when(equals(count(own_hand), 0), effect("make_veteran", target=SOURCE)))
    yield "unit_7th_brigade_anzac", dict(veteran_upgrade="card_unit_7th_brigade_anzac_vet", effects=[
        trigger("deploy", effect("discard_cards", target=target("first", own_hand)), promote_empty),
        trigger("becoming_veteran", draw(2)),
        *(trigger(event, promote_empty, active_in="board") for event in ("other_played_from_hand", "other_covert_played_from_hand", "other_discarded"))])
    yield "unit_7th_brigade_anzac_vet", {}

    infantry_at_one = board("friendly", kind="infantry", max_defense=1, unrevealed_covert=False)
    yield "unit_511th_regiment", dict(**aura(target("all", infantry_at_one), 2, veteran_only=True),
        combat={"rookie_damage_floor": True}, veteran_upgrade="card_unit_511th_regiment_vet", effects=[
            trigger("damaged", when(condition("less_or_equal", left=1, right=spent),
                effect("make_veteran", target=SOURCE)), active_in="board")])
    yield "unit_511th_regiment_vet", {}

    ski_skip = "ski_troops_skip"
    ski_armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
    other_ski = query("friendly", "hand", card="card_event_ski_troops", exclude_source=True)
    yield "event_ski_troops", dict(combat={"countermeasure": True, "counter_after_play": True}, effects=[
        trigger("other_played_from_hand", when(ski_armed, when(subject(board("enemy")),
            when(condition("memory_exists", target=SOURCE, key=ski_skip), remember(ski_skip, None), otherwise=[
                effect("for_each", query=other_ski, effects=[when(condition("less_or_equal", left=1,
                    right=number("countermeasure_active", target=BOUND)), effect("memory", target=BOUND, key=ski_skip, value=1))]),
                effect("trigger_countermeasure", target=SOURCE), effect("suppress", target=SUBJECT), create("unit_sissi")]))), active_in="hand")])

    corps_edges = "corps_command_edges"
    corps_left, corps_right = corps_edges + "_left", corps_edges + "_right"
    corps_reactions = [when(equals(memory(key), number("card_id", target=SUBJECT)),
        effect("destroy", target=target("random", enemies)), remember(key, None)) for key in (corps_left, corps_right)]
    yield "event_corps_command", dict(effects=[trigger("deploy", with_card(target("first", own_hand),
        remember(corps_left, number("card_id", target=BOUND))), with_card(target("first", own_hand | {"rightmost_hand": True}),
        remember(corps_right, number("card_id", target=BOUND)))),
        *(trigger(event, when(subject(query("friendly", "any")), *corps_reactions), active_in="discard")
          for event in ("other_played_from_hand", "countermeasure_triggered"))])

    flank_targets = "mountain_howitzer_targets"
    yield "unit_3_7_inch_mountain_howitzer", dict(effects=[
        trigger("before_attack", effect("remember_targets", key=flank_targets,
            target=target("all", query("enemy", "board", left_of="subject", unrevealed_covert=False)))),
        trigger("after_attack", hit({"kind": "remembered", "key": flank_targets}, number("attack", target=SOURCE)),
            effect("remember_targets", key=flank_targets))])
    silent_turn = "silent_seventh_last_draw_turn"
    silent_draws = "silent_seventh_draw_count"
    silent_reaction = when(not_veteran, when(subject(query("friendly", "any")), when(played_at_edge(SUBJECT),
        when(condition("not", condition=equals(memory(silent_turn), number("turn"))),
            remember(silent_turn, number("turn")), draw(),
            remember(silent_draws, number("add", left=memory(silent_draws), right=1)),
            when(equals(memory(silent_draws), 3), effect("make_veteran", target=SOURCE))))))
    yield "unit_the_silent_seventh", dict(veteran_upgrade="card_unit_the_silent_seventh_vet",
        combat={"veteran_discounts_leftmost": True}, effects=[
            *(trigger(event, silent_reaction, active_in="board") for event in ("other_played_from_hand", "other_covert_played_from_hand")),
            trigger("reset", remember(silent_turn, None), remember(silent_draws, None))])
    yield "unit_the_silent_seventh_vet", {}


def oceania_storm_review_notes(report):
    groups = {
        "Track whether each card instance began in the owner's deck, including generated cards entering the deck later.": (
            "unit_2nd_west_africa", "unit_46th_indian_brigade", "unit_the_tigers", "event_regia_marina", "unit_93rd_messina"),
        "Needs the native post-operation event and an accurate record of the paid operation cost.": (
            "event_claim_objective", "event_detailed_recon", "event_sustained_pressure", "unit_182_landwehr", "unit_blue_legion"),
        "Needs to update the discount when the right-most card in hand changes.": ("event_guerilla_warfare_school",),
        "Needs to account for native hand-position callbacks and hidden plays.": (
            "event_corps_command", "unit_7th_brigade_anzac", "unit_the_silent_seventh"),
        "Needs the corresponding ongoing weather discount at draw, spawn, reset, and turn boundaries.": (
            "event_surprise_engagement", "unit_coastwatchers"),
        "Needs a directional board effect that follows changes in board position.": (
            "unit_3_7_inch_mountain_howitzer", "unit_flaming_matilda_anzac", "unit_raaf_walrus"),
    }
    for note, names in groups.items():
        for name in names:
            row = report.get("card_" + name)
            if row and row["status"] == "needs review":
                row["review_note"] = note


def vanilla(card, cpp):
    raw = card["raw"]
    return (card["type"] in KINDS - {"order"} and not card["text"].strip()
            and not card["usedTriggers"] and not card["chooseOneCards"]
            and not set(card["flags"]) - FLAGS
            and not any(value for key, value in raw.items()
                        if key.startswith(("custom", "select", "receivedAbilities", "can", "cipher")))
            and cpp.strip() == '#include "bpir_rt.h"')


def definition(card, code, spec):
    raw = card["raw"]
    combat = {mapped: True for flag, mapped in KEYWORDS.items() if card["flags"].get(flag)}
    if raw.get("heavyArmor"):
        combat["armor"] = raw["heavyArmor"]
    combat.update(spec.get("combat", {}))
    tags = card["gameplayTags"] + ["rarity." + card["rarity"]]
    if raw.get("isReserved"):
        tags.append("reserved")
    if card["cardSet"] == "OnlySpawnable":
        tags.append("only_spawnable")
    if raw.get("notAttainable") or raw.get("isNotAttainable"):
        tags.append("not_attainable")
    kind = "order" if combat.get("countermeasure") else card["type"]
    return dict(id=card["id"], title=card["name"], kind=kind, faction=card["faction"],
                native_code=code, tags=tags, attack=raw.get("attack", 0), defense=raw.get("defense", 0),
                operation_cost=raw.get("operationCost", 0), cost=raw.get("kredits", 0),
                blitz=card["flags"].get("hasBlitz", False),
                **{key: value for key, value in spec.items() if key != "combat"},
                **({"combat": combat} if combat else {}))


def references(value):
    if isinstance(value, dict):
        if value.get("op") in {"create", "create_in_deck", "convert", "replace_board_units", "discard_then_create"} and not value.get("copy_from"):
            yield value["card"]
        if value.get("op") in {"create_random", "sample_cards", "select_card", "convert_random_same_cost", "pass_destruction",
                            "spawn_static_cost_combination", "spawn_static_attack_pair", "radar_alert"}:
            yield from value.get("pool", [])
        if replacement := value.get("replacement"):
            if isinstance(replacement, dict):
                yield from replacement.get("pool", [])
        if value.get("op") == "select_from_groups":
            for group in value["groups"]:
                yield from group
        if value.get("op") == "spawn_static_choices":
            for pool in value["pools"]:
                yield from pool
        if value.get("op") == "sabotage_hand" and value.get("replacement"):
            yield value["replacement"]
        for key in ("veteran_upgrade", "escorts_definition"):
            if key in value:
                yield value[key]
        for child in value.values():
            yield from references(child)
    elif isinstance(value, list):
        for child in value:
            yield from references(child)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bpir", type=Path)
    parser.add_argument("cards_dir", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--report", type=Path, required=True)
    supplements = parser.add_mutually_exclusive_group()
    supplements.add_argument("--allegiance", action="store_true", help="Build the Allegiance supplement on top of Base")
    supplements.add_argument("--tow", action="store_true", help="Build the ToW directory supplement on top of Base and Allegiance")
    supplements.add_argument("--breakthrough", action="store_true", help="Build the Breakthrough supplement")
    supplements.add_argument("--legions", action="store_true", help="Build the Legions supplement")
    supplements.add_argument("--world-at-war", action="store_true", help="Build the WorldAtWar supplement")
    supplements.add_argument("--brothers-in-arms", action="store_true", help="Build the BrothersInArms supplement")
    supplements.add_argument("--winter-war", action="store_true", help="Build the WinterWar supplement")
    supplements.add_argument("--covert-op", action="store_true", help="Build the CovertOp supplement")
    supplements.add_argument("--blood-and-iron", action="store_true", help="Build the BloodAndIron supplement")
    supplements.add_argument("--naval-warfare", action="store_true", help="Build the NavalWarfare supplement")
    supplements.add_argument("--homefront", action="store_true", help="Build the Homefront supplement")
    supplements.add_argument("--oceania-storm", action="store_true", help="Build the Oceania Storm supplement")
    args = parser.parse_args()
    original = read_definitions()
    if args.naval_warfare or args.homefront or args.oceania_storm:
        preceding = ("base", "allegiance", "tow", "breakthrough", "legions", "worldatwar",
                     "brothersinarms", "winterwar", "covertop", "bloodandiron")
        if args.homefront or args.oceania_storm:
            preceding += ("navalwarfare",)
        if args.oceania_storm:
            preceding += ("homefront",)
        for pack in preceding:
            original.update((card["id"], card) for card in read_json(ROOT / f"engine/data/training-{pack}.json")["cards"])
    if args.allegiance or args.tow or args.breakthrough or args.legions or args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-base.json")["cards"])
    if args.tow or args.breakthrough or args.legions or args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-allegiance.json")["cards"])
    if args.breakthrough or args.legions or args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-tow.json")["cards"])
    if args.legions or args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-breakthrough.json")["cards"])
    if args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-legions.json")["cards"])
    if args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-worldatwar.json")["cards"])
    if args.winter_war or args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-brothersinarms.json")["cards"])
    if args.covert_op or args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-winterwar.json")["cards"])
    if args.blood_and_iron:
        original.update((card["id"], card) for card in read_json(ROOT / "engine/data/training-covertop.json")["cards"])
    card_set = ("OceaniaStorm" if args.oceania_storm else "Homefront" if args.homefront else "NavalWarfare" if args.naval_warfare else "BloodAndIron" if args.blood_and_iron else "CovertOp" if args.covert_op else "WinterWar" if args.winter_war else "BrothersInArms" if args.brothers_in_arms else "WorldAtWar" if args.world_at_war else "Legions" if args.legions else "Breakthrough" if args.breakthrough else "ToW" if args.tow
                else "Allegiance" if args.allegiance else "Base")
    catalog = {card["id"]: card for card in read_json(ROOT / "local-data/training_cards.json")}
    codes = {d["card"]: d["deck_code_id"] for d in read_json(ROOT / "local-data/deckCodeIDsTable2.json")}
    hashes = read_json(HASHES)
    static_order = read_json(ROOT / "local-data/client_static_order.json")
    if args.oceania_storm:
        reviewed = oceania_storm_recipes()
    elif args.homefront:
        reviewed = homefront_recipes()
    elif args.naval_warfare:
        reviewed = naval_warfare_recipes(catalog, static_order)
    elif args.blood_and_iron:
        reviewed = blood_and_iron_recipes(catalog, static_order)
    elif args.covert_op:
        reviewed = list(covert_op_recipes(catalog, static_order)) + list(covert_op_candidate_recipes(catalog, static_order))
    elif args.winter_war:
        reviewed = list(winter_war_recipes(catalog, static_order)) + list(winter_war_finland_recipes())
    elif args.brothers_in_arms:
        reviewed = brothers_in_arms_recipes(catalog, static_order)
    elif args.world_at_war:
        reviewed = world_at_war_recipes(catalog, static_order)
    elif args.legions:
        reviewed = legions_recipes(catalog)
    elif args.breakthrough:
        reviewed = breakthrough_recipes(catalog, static_order)
    elif args.tow:
        reviewed = tow_recipes(catalog, static_order)
    elif args.allegiance:
        reviewed = allegiance_recipes()
    else:
        candidates = static_pool(catalog, static_order, "card_unit_ki_27_nate", "Japan", KINDS - {"order"}, 1)
        if not candidates:
            parser.error("Ki-27 NATE has an empty static pool")
        atlantic = static_pool(catalog, static_order, "card_event_atlantic_convoy", "USA", KINDS - {"order"}, 3)
        if not atlantic:
            parser.error("ATLANTIC CONVOY has an empty static pool")
        soviet_infantry = static_pool(catalog, static_order, "card_unit_13th_rifle_regiment", "Soviet", {"infantry"}, 99)
        if not soviet_infantry:
            parser.error("13th RIFLE REGIMENT has an empty static pool")
        reviewed = recipes(candidates, atlantic, soviet_infantry)
    plans = {"card_" + name: spec for name, spec in reviewed}
    report, imported = {}, {}
    allies = ("France", "Italy", "Poland") if args.legions or args.world_at_war or args.brothers_in_arms or args.winter_war or args.covert_op or args.blood_and_iron else ("France", "Italy", "Neutral") if args.breakthrough else ("France", "Italy") if args.allegiance else ()
    if args.winter_war or args.blood_and_iron:
        allies += ("Finland",)
    if args.naval_warfare or args.homefront or args.oceania_storm:
        allies = ("France", "Italy", "Poland", "Finland", "ANZAC", "Neutral")
    nations = FACTIONS + allies
    for nation in nations:
        root = args.cards_dir / nation
        directory = root / ("BloodIron" if args.blood_and_iron else card_set) if nation not in allies else root
        if not directory.is_dir():
            parser.error(f"Missing {card_set} directory: {directory}")
        assets = {(asset, False) for asset in directory.rglob("card*.uasset") if nation not in allies}
        if args.allegiance:
            # Some Allegiance cards live outside the set's named asset directories.
            assets.update((asset, False) for asset in root.rglob("card*.uasset")
                          if catalog.get(asset.stem, {}).get("cardSet") == "Expansion2019")
            if nation == "France":
                assets.update(((root / "specialCards/card_event_resistance_new.uasset", True),
                               (root / "events/card_event_frappe.uasset", True)))
        elif args.breakthrough:
            assets.update((asset, False) for asset in root.rglob("card*.uasset")
                          if catalog.get(asset.stem, {}).get("cardSet") == "Breakthrough")
            if nation == "Neutral":
                assets.update((asset, True) for asset in root.glob("events/card_event_*.uasset")
                              if asset.stem in plans)
            if nation == "USA":
                assets.add((root / "specialCards/card_unit_47th_infantry_regiment_vet.uasset", True))
            current = {asset.stem for asset, _ in assets}
            assets.update((asset, True) for asset in root.rglob("card*.uasset")
                          if asset.stem in plans and asset.stem not in current and asset.stem not in original)
        elif card_set not in {"Base", "ToW"}:
            assets.update((asset, False) for asset in root.rglob("card*.uasset")
                          if catalog.get(asset.stem, {}).get("cardSet") in ({card_set, "CovertOps"} if args.covert_op else {card_set}))
            current = {asset.stem for asset, _ in assets}
            assets.update((asset, True) for asset in root.rglob("card*.uasset")
                          if asset.stem in plans and asset.stem not in current
                          and (asset.stem not in original or args.winter_war and asset.stem == "card_unit_sissi"))
        elif not args.tow:
            assets.update((args.cards_dir / folder / (name + ".uasset"), True)
                          for name, folder in DEPENDENCIES.items() if folder.split("/")[0] == nation)
        for asset, dependency in sorted(assets):
            name = asset.stem
            if name in report:
                parser.error(f"Duplicate {card_set} card: {asset}")
            row = report[name] = {"folder": nation, "status": "needs review"}
            card = catalog.get(name)
            if card:
                row.update(title=card["name"], native_code=codes.get(name), triggers=card["usedTriggers"])
                if card_set != "Base":
                    row["card_set"] = card["cardSet"]
            if dependency:
                row["dependency"] = True
            if name in original and not (args.allegiance and name == "card_unit_2e_brigade"
                                         or args.breakthrough and dependency and name in plans
                                         or args.winter_war and name == "card_unit_sissi"):
                row["status"] = "existing"
                continue
            if not card or name not in codes or (not dependency and not codes[name] and card["cardSet"] != "OnlySpawnable"):
                row["status"] = "missing metadata or code"
                continue
            spec = plans.get(name)
            if spec is None and (card["text"].strip() or card["type"] not in KINDS - {"order"}):
                continue
            if spec is not None:
                digest = sha256(asset.read_bytes() + asset.with_suffix(".uexp").read_bytes()).hexdigest()
                if hashes.get(name) != digest:
                    row["status"] = "asset revision changed"
                    continue
                combat = spec.get("combat", {})
                handled_flags = FLAGS | {key for key, flag in (("hasAlpine", "alpine"), ("hasMobilize", "mobilize"), ("hasCovert", "covert"))
                                         if combat.get(flag)}
                if args.tow and name in {"card_unit_panzer_iii_g_desert", "card_event_exploit_the_gap"}:
                    handled_flags |= {"hasPincer", "hasScrying"}
                if (args.breakthrough or args.world_at_war or args.brothers_in_arms) and any(step.get("op") == "pair_stat"
                        for binding in spec.get("effects", []) for step in binding["effects"]):
                    handled_flags.add("hasPincer")
                raw_abilities = card["raw"].get("receivedAbilitiesFromCards") or []
                static_abilities = {ability.get("Key") for ability in raw_abilities} if isinstance(raw_abilities, list) else set()
                handled_abilities = {key for key, flag in (("cantRetreat", "cannot_retreat"),
                    ("cantBeSuppressed", "cannot_be_suppressed"), ("CantLoseShock", "cannot_lose_shock"), ("cantMove", "cannot_move"), ("cantAttack", "cannot_attack"), ("lethal", "lethal")) if combat.get(flag)}
                if (set(card["flags"]) - handled_flags
                        or card["raw"].get("customName1", "") not in ("", MOBILE, "gotchaAfterPlayFromHand",
                            "endofturn1", "endofturn2", "canTargetCovert", "canTargetCovert;gotchaAfterPlayFromHand", "cantAttack;endofturn1", "cantBeTargetedByEnemyOrder",
                            "isAlsoTank;CanMoveAndAttackInTheSameTurn", "startofturn0", "startofturn1", "hidePassiveEffect", "AlwaysSelectedAsRandom")
                        or raw_abilities and not combat.get("excess_damage") and (
                            not isinstance(raw_abilities, list) or not static_abilities.issubset(handled_abilities))):
                    row["status"] = "unsupported static behavior"
                    continue
            else:
                cpp = subprocess.run([args.bpir, "cpp", asset], capture_output=True, encoding="utf-8", check=True)
                if not vanilla(card, cpp.stdout):
                    continue
                spec = {}
            result = subprocess.run([args.bpir, "check", asset], capture_output=True, encoding="utf-8", check=True)
            if not re.search(r"checked \d+ functions: 0 errors, 0 warnings", result.stdout):
                row["status"] = "BPIR check warnings or errors"
                continue
            imported[name] = definition(card, codes[name], spec)
            row["status"] = "imported"

    while True:
        available = original.keys() | imported.keys()
        blocked = {name: sorted(set(references(d)) - available) for name, d in imported.items()}
        blocked = {name: missing for name, missing in blocked.items() if missing}
        if not blocked:
            break
        for name, missing in blocked.items():
            elite = args.tow and name.removeprefix("card_") in TOW_ELITE_ORDERS
            if elite:
                report[name].update(status="missing elite pool definitions", cards=missing,
                                    pool_size=len(set(references(imported[name]))))
            else:
                report[name].update(status="missing generated cards", cards=missing)
            del imported[name]

    if args.oceania_storm:
        oceania_storm_review_notes(report)
    elif args.naval_warfare:
        for name, reason in (
            ("card_event_harass", "Its same-cost candidate buckets use the cross-nation native unit pool."),
            ("card_event_pilot_escape", "Develop uses the native air pool for the player's main nation."),
        ):
            if report[name]["status"] == "missing generated cards":
                report[name].update(status="missing random pool definitions", reason=reason,
                    pool_size=len(set(references(plans[name]))))
    elif args.blood_and_iron:
        blood_and_iron_review_notes(report)
    elif args.covert_op:
        covert_op_review_notes(report)
    elif args.winter_war:
        for name in ("card_event_ingenuity", "card_event_mountain_offense"):
            row = report[name]
            if row["status"] == "missing generated cards":
                row.update(status="missing random pool definitions",
                           reason="The native pool order and every candidate definition are required.")
    elif args.allegiance:
        allegiance_review_notes(report)
    elif args.breakthrough:
        breakthrough_review_notes(report)
        breakthrough_pool_notes(report, catalog, static_order, available)
    elif args.brothers_in_arms:
        brothers_in_arms_review_notes(report, catalog, static_order, available)
    elif args.world_at_war:
        world_at_war_review_notes(report, catalog, static_order, available)
    elif args.legions:
        for card, kinds, factions, detail in (
            ("card_event_mass_deployment", KINDS - {"order"}, ("USA",),
             "The native cost table is available. The full US unit pool and the three-unit sampler are required."),
            ("card_event_refit", {"tank"}, (*FACTIONS, "France", "Italy", "Poland"),
             "Select a same-faction tank for the live sacrifice cost +3; do not filter the static pool by coverage."),
        ):
            candidates = {candidate for faction in factions for candidate in
                          static_pool(catalog, static_order, card, faction, kinds, 99)}
            report[card].update(status="missing random pool definitions", pool_size=len(candidates), reason=detail,
                cards=[candidate for candidate in static_order if candidate in candidates and candidate not in available])
    elif card_set == "Base":
        report_base_pools(report, catalog, static_order, available)

    write_json(args.output, dict(id=f"training-{card_set.lower()}", version=1, cards=list(imported.values())))
    write_json(args.report, report)
    for nation in nations:
        print(nation, dict(Counter(r["status"] for r in report.values()
                                  if r["folder"] == nation and not r.get("dependency"))))


def breakthrough_pool_notes(report, catalog, static_order, available):
    mass = "card_event_mass_deployment"
    seaborne = "card_event_seaborne_invasion"
    yank = "card_event_yank_the_army_weekly"
    army = static_pool(catalog, static_order, mass, "USA", KINDS - {"order"}, 99)
    infantry = static_pool(catalog, static_order, seaborne, "USA", {"infantry"}, 99)
    attacks = {card: catalog[card]["raw"].get("attack", 0) for card in infantry}
    attack_values = set(attacks.values())
    pairs = [card for card, attack in attacks.items() if 6 - attack in attack_values]
    retribution = [card for card in static_order
                   if "subtype.retribution" in catalog[card]["gameplayTags"]]
    blocked = report["card_event_allied_research_effort"]
    if blocked["status"] != "missing generated cards":
        return
    blocked["nested_pools"] = {
        card: {"pool_size": len(pool), "missing": [candidate for candidate in pool if candidate not in available],
               "required_behavior": rule}
        for card, pool, rule in (
            (mass, army, "Read the native cost-combination table and draw in its roll order."),
            (seaborne, pairs, "Roll an attack value before drawing the two infantry; retry missing pairs."),
            (yank, retribution, "Develop a Retribution option and dispatch the native develop callback."),
        )
        if card in blocked["cards"]
    }


def breakthrough_review_notes(report):
    pending_rules = {
        "event_confusion": "Temporary change of control and return to the original owner.",
        "event_minority_recruits": "Change of control, preserving original owner and row constraints.",
        "unit_royal_scots": "Native random-target priority, including the hand and tie resolution.",
        "unit_35th_mountain_rifles": "Replace deck discard with a deployment before removal.",
        "unit_60th_infantry_regiment": "On-fully-repaired hook and new copy placement.",
        "event_overcast": "Forecast opens the three weather options and their follow-up cards.",
        "unit_me_410_hornisse": "Capture the draw result by instance, then read its final hand cost.",
        "event_seize_the_initiative": "Spawn an opposing copy with its persisted numeric level and adjusted cost.",
        "unit_47th_infantry_regiment": "Verify extra kredit slots above 12 and adjacent veteran copy.",
        "unit_128th_rifles": "Pincer keyword grant and source-specific removal.",
        "unit_57mm_m1943": "Pincer keyword grant and source-specific removal.",
        "unit_222th_guard_rifles": "Heal through an active Pincer link on the owner's end turn.",
        "unit_t_28_pincer": "Redirect the pre-destruction transition while its Pincer link is active.",
        "unit_5_panzergrenadier": "Resolve combat survival callbacks over active Pincer links.",
        "unit_117th_zhytomyr": "Add outgoing combat damage to friendly units with Ambush.",
    }
    pending_review = {
        "event_long_range_desert_group": "Confirm the granted lethal callback's attribution and reset rules.",
        "event_greater_purpose": "Confirm duplicate-grant handling and destruction attribution.",
        "event_reckless_assault": "Confirm damage-to-own-HQ recursion and duplicate-grant handling.",
        "event_yamato": "Confirm persistent destruction grants across the deck, hand and board.",
        "event_sniped": "Only one active copy may trigger on an attack. Verify attack and defense set-value behavior.",
        "unit_raf_ground_crew": "Verify per-source Spitfire discounts and deployment callbacks after reset or re-entry.",
        "event_allied_research_effort": "Resolve both complete native candidate pools and choice handling.",
    }
    for names, status in ((pending_rules, "missing engine rule"), (pending_review, "needs review")):
        for name, reason in names.items():
            row = report.get("card_" + name)
            if row and row["status"] == "needs review":
                row.update(status=status, reason=reason)


def allegiance_review_notes(report):
    groups = {
        "Different choice branches need different target rules": (
            "event_magic", "event_shore_bombardment", "event_strafing", "event_barrage", "event_veteran_pilots"),
        "Depends on automatic RESISTANCE play during a draw": (
            "event_arming_resistance", "event_liberation", "event_test_resistance2", "unit_french_expedition"),
        "Depends on Mobilize grants, removal or lifecycle callbacks": (
            "unit_1st_airborne", "event_sortie", "unit_155_c_model_1917", "unit_48e_regiment", "unit_french_p_36"),
        "Deck selection must preserve both the chosen instance and the remaining deck order": (
            "event_spoils_of_war", "unit_panzer_iii_h"),
        "Needs a hidden-hand selection that preserves the sampled instance IDs": ("event_sabotage",),
    }
    for reason, names in groups.items():
        for name in names:
            row = report.get(f"card_{name}")
            if row and row["status"] == "needs review":
                row["review_note"] = reason


def report_base_pools(report, catalog, static_order, available):
    radar = "card_event_radar_alert"
    radar_pool = static_pool(catalog, static_order, radar, "Britain", AIR, 99)
    missing = [candidate for candidate in radar_pool if candidate not in available]
    if missing and report[radar]["status"] == "needs review":
        report[radar].update(status="missing random pool definitions", pool_size=len(radar_pool), cards=missing)

    seaborne = "card_event_seaborne_invasion"
    infantry = static_pool(catalog, static_order, seaborne, "USA", {"infantry"}, 99)
    printed_attack = {name: catalog[name]["raw"].get("attack", 0) for name in infantry}
    attack_values = set(printed_attack.values())
    pairs = [name for name in infantry if 6 - printed_attack[name] in attack_values]
    missing = [name for name in pairs if name not in available]
    if missing and report[seaborne]["status"] == "needs review":
        report[seaborne].update(status="missing random pool definitions", pool_size=len(pairs), cards=missing)

    # A sacrifice may be a unit from another nation and its current cost may have changed.
    # Enumerate the possible static rewards across factions before narrowing to a live target.
    for order, extra in (("card_event_ural_factories", 1), ("card_event_red_banner", 2)):
        pool = [name for name in static_order if (card := catalog[name])["type"] in KINDS - {"order"}
                and card["cardSet"] in ACTIVE_CARD_SETS and card["raw"].get("kredits", 0) >= extra
                and (catalog[order]["raw"].get("isReserved") or not card["raw"].get("isReserved"))]
        missing = [name for name in pool if name not in available]
        if missing and report[order]["status"] == "needs review":
            report[order].update(status="missing random pool definitions", pool_size=len(pool), cards=missing)

if __name__ == "__main__":
    main()
