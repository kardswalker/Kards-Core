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


    yield from remaining_recipes()


def remaining_recipes():
    second = {"kind": "second_chosen"}
    instigator = {"kind": "instigator"}
    bound = {"kind": "bound"}
    hq = lambda side: target("first", query(side, "board", kind="hq"))
    own_hq, enemy_hq = hq("friendly"), hq("enemy")
    own_hq_query = query("friendly", "board", kind="hq")
    friends = board("friendly", unrevealed_covert=False)
    enemies = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    all_friends = target("all", friends)
    pair = {"kind": "list", "targets": [CHOSEN, second]}
    all_ = lambda *tests: condition("and", conditions=list(tests))
    neg = lambda test: condition("not", condition=test)
    exists = lambda to: condition("exists", target=to)
    has = lambda q: exists(target("first", q))
    le = lambda a, b: condition("less_or_equal", left=a, right=b)
    num = lambda what, to: number(what, target=to)
    op = lambda to, amount: effect("operation_cost", target=to, amount=amount)
    add = lambda a, b: number("add", left=a, right=b)
    hit = lambda to, amount: effect("damage", target=to, amount=amount)
    memorized = lambda key: number("memory", target=SOURCE, key=key)
    memo = lambda key, value: effect("memory", target=SOURCE, key=key, value=value)
    changed = lambda event: equals(number("event_method"), event)
    own_turn = number("turn")
    near = lambda card: add(num("position", card), 1)
    alive = lambda to: matching(to, board())
    slot = lambda area: le(number("count", query=board("friendly", area)), 3)
    muzzle = lambda to: effect("suppress", target=to)
    pin = lambda to: effect("pin", target=to)
    finish = lambda *steps: trigger("end_turn", *steps, active_in="board", turn_side="friendly")
    restricted = lambda enabled: effect("gameplay_rule", side="enemy", restriction="no_orders", enabled=enabled)
    def muster(card, side="friendly", zone="support", **options):
        return effect("create", card="card_" + card, side=side, zone=zone, muster=True, **options)

    def grant(to, key, *bindings):
        return effect("grant_ability", target=to, key=key, bindings=list(bindings))

    def dual(first, other, *steps, same_controller=False, swap_control=False, when_required=None, choices=(), **extra):
        rule = {"query": other}
        if same_controller:
            rule["same_controller"] = True
        if swap_control:
            rule["swap_control"] = True
        if when_required:
            rule["when"] = when_required
        if choices:
            rule["choices"] = list(choices)
        return deploy(*steps, required=first, second_targeting=rule, **extra)

    def gotcha(event, test, *steps, after_play=False):
        activated = matching(SOURCE, query("friendly", "hand", active_countermeasure=True))
        return dict(**on(event, when(all_(activated, test),
            effect("trigger_countermeasure", target=SOURCE, instigator=instigator), *steps),
            active_in="hand", turn_side="enemy"),
            combat={"countermeasure": True, "counter_after_play": after_play})

    advance_damage = trigger("move_to_frontline", hit(enemy_hq, 2))
    yield "card_event_brandenburgers", dual(friends, enemies, effect("fight_as", dealer=CHOSEN, target=second))
    yield "card_event_command_and_conquer", dual(friends, friends, grant(pair, "command_and_conquer", advance_damage))
    yield "card_event_humble", dual(enemies, enemies, *[
        when(alive(to), hit(to, 3), when(matching(to, board("enemy", "discard")),
            muster("unit_routed_troops", "enemy"))) for to in (CHOSEN, second)
    ])
    yield "card_event_tactical_maneuvers_ger", dual(units, units,
        effect("swap_board_positions", first=CHOSEN, target=second), same_controller=True)
    yield "card_unit_125_border_defense", dual(enemies, enemies, when(exists(second),
        effect("fight_as", dealer=CHOSEN, target=second, allow_friendly=True)))
    yield "card_event_planned_offensive_sov", dual(friends, friends,
        stat("attack", CHOSEN, 2), stat("attack", second, 2),
        effect("for_targets", target=all_friends, effects=[when(neg(equals(num("card_id", bound), num("card_id", CHOSEN))),
            when(neg(equals(num("card_id", bound), num("card_id", second))), stat("attack", bound, 1)))]))
    yield "card_event_strike_at_the_rear", dual(units, units,
        hit(CHOSEN, 2), when(exists(second), hit(second, 2)), choose_one_count=2,
        choice_targets=[units, units], choices=[1])
    yield "card_event_brotherhood_of_the_fbi", dual(board(kind="fighter"), board(kind="bomber"),
        *buff(CHOSEN, 1, 2), when(exists(second), effect("kredits", side="friendly", amount=-1),
        *buff(second, 2, 2)), when_required=all_(le(2, number("kredits", side="friendly")), has(board(kind="bomber"))))
    swap_stats = (("attack", "attack", "set_stat"), ("defense", "defense", "set_stat"),
                  ("operation", None, "operation_base"), ("kredit_cost", None, "kredit_cost"))
    swaps = []
    for name, stat_name, op_name in swap_stats:
        key = "voroshilov_" + name
        field = "amount" if op_name == "kredit_cost" else "value"
        options = {"stat": stat_name} if stat_name else ({"set": True} if op_name == "kredit_cost" else {})
        swaps.extend([memo(key, num(name, CHOSEN)),
                      effect(op_name, target=CHOSEN, **{field: num(name, second)}, **options),
                      effect(op_name, target=second, **{field: memorized(key)}, **options), memo(key, None)])
    yield "card_unit_51st_voroshilov", dual(friends, friends, when(exists(second), *swaps))
    yield "card_unit_sampaio_regiment", dict(**dual(friends, friends, when(exists(second), *buff(pair, 1, 1),
        effect("advance_units", target=pair, forced=True))), auras=[
        {"target": SOURCE, "attack": 0, "operation": -3, "source_in_front": True}])
    yield "card_event_go_time", dict(**dual(units, units, *buff(pair, 1, 1), op(pair, -1)) | {
        "effects": [trigger("deploy", *buff(pair, 1, 1), op(pair, -1)),
                    trigger("end_turn", effect("hand_to_deck", target=SOURCE, random_position=True), draw(),
                            active_in="hand", turn_side="friendly")]})

    yield "card_event_air_raid", dict(effects=[
        trigger("deploy", pin(all_units(ground_only=True, unrevealed_covert=False)), restricted(True)),
        trigger("end_turn", restricted(False), active_in="discard", turn_side="enemy"),
    ])
    adj = all_units(adjacent_to=CHOSEN, unrevealed_covert=False)
    has_fighter = has(board("friendly", kind="fighter"))
    has_bomber = has(board("friendly", kind="bomber"))
    yield "card_event_battleship_row", deploy(pin(CHOSEN), when(has_bomber,
        when(has_fighter, effect("for_targets", target=adj, effects=[pin(bound), muzzle(bound)])),
        muzzle(CHOSEN), otherwise=[when(has_fighter, pin(adj))]), required=units)

    yield "card_event_intervention", deploy(muster("unit_neutral_guard", position=near(own_hq)),
        grant(CREATED, "cantAttack"), grant(CREATED, "cantMove"))
    invasion = trigger("move_to_frontline", muster("unit_neutral_guard", "enemy", position=near(enemy_hq)))
    yield "card_event_invasion", deploy(*[step for _ in range(2) for step in
        (muster("unit_panzer_token"), grant(CREATED, "invasion", invasion))])
    yield "card_event_the_pact_expands", deploy(muster("unit_panzer_token"),
        effect("grant_mobilize", target=CREATED), grant(CREATED, "pact_expands", advance_damage))
    yield "card_event_shadow_scheme", deploy(*[step for _ in range(2) for step in
        (muster("unit_gladiator"), grant(CREATED, "destruction", trigger("death", *create_seen_in_hand("unit_spitfire"))))])
    yield "card_event_set_up_to_fall", deploy(*[step for _ in range(2) for step in
        (muster("unit_neutral_guard", "enemy", position=near(enemy_hq)),
         grant(CREATED, "destruction", trigger("death", effect("draw", side="enemy", count=2))))])
    yield "card_event_victory_monument", deploy(*buff(CHOSEN, 1, 2), grant(CHOSEN, "destruction",
        trigger("death", *create_seen_in_hand("event_victory_monument"),
            when(le(num("defense", own_hq), 10), *create_seen_in_hand("event_victory_monument")))),
        required=units)
    yield "card_unit_13e_dble", dict(auras=[{"target": all_units("friendly", faction="Neutral"),
        "attack": 1, "operation": -1}])
    yield "card_unit_6th_gurkha_rifles", on("other_gained_defense",
        when(all_(subject(own_hq_query), neg(equals(memorized("gurkha_buffed"), own_turn))),
            memo("gurkha_buffed", own_turn), *buff(all_units("friendly", faction="Neutral"), 1, 2)),
        active_in="board")
    yield "card_unit_sd_kfz_232_6_rad", on("other_enter_play", when(
        all_(changed(6), subject(board("friendly", kind="tank"))), *buff(SUBJECT, 1, 1),
        effect("grant_blitz", target=SUBJECT)), active_in="board")
    yield "card_event_reactivation", deploy(effect("for_targets",
        target={"kind": "friendly_units_destroyed_since", "turn": number("subtract", left=own_turn, right=1)},
        effects=[muster("unit_routed_troops")]))
    yield "card_event_patriotic_appeal", deploy(grant(CHOSEN, "patriotic_appeal",
        trigger("other_damage", when(all_(subject(own_hq_query), matching(instigator, query("friendly", "any"))),
            stat("attack", SOURCE, 1)))), required=units)
    yield "card_unit_52nd_rifle_regiment", dict(effects=[
        trigger("deploy", when(exists(CHOSEN), hit({"kind": "list", "targets": [CHOSEN, own_hq]}, 2))),
        trigger("other_damage", when(subject(own_hq_query), *buff(SOURCE, 1, 1)), active_in="board"),
        trigger("damage", when(subject(own_hq_query), *buff(SOURCE, 1, 1)), active_in="board"),
    ], targeting=units, targeting_optional=True)
    yield "card_unit_7th_ascari", on("other_damage", when(
        matching(instigator, board("friendly", faction="Italy", air_only=True)),
        stat("defense", own_hq, number("event_amount"))), active_in="board")
    yield "card_unit_m3a1_satan", deploy(draw(), when(le(1, number("kredits", side="friendly")),
        effect("kredits", side="friendly", amount=-1), otherwise=[
            effect("hand_target", query=query("friendly", "hand"),
                effects=[effect("hand_to_deck", target=bound)])]))
    yield "card_event_counter_battery", gotcha("other_before_attack", subject(enemies), hit(SUBJECT, 2))
    yield "card_event_dawn_and_dusk", gotcha("other_played_from_hand", all_(subject(enemies), slot("support")),
        muster("unit_spitfire"), effect("fight_as", dealer=CREATED, target=SUBJECT), after_play=True)
    yield "card_event_westerplatte", gotcha("other_move_to_frontline", all_(subject(enemies), slot("support")),
        muster("unit_35th_infantry_regiment", position=near(own_hq)))
    yield "card_event_disastrous_victory", gotcha("attack_switch_target", all_(subject(enemies),
        all_(matching(CHOSEN, query("friendly", "board")),
            neg(all_(matching(CHOSEN, query("friendly", "support")), neg(slot("support")))))),
        when(matching(CHOSEN, query("friendly", "front")),
            muster("unit_neutral_guard", zone="front", position=near(CHOSEN)),
            otherwise=[muster("unit_neutral_guard", position=near(CHOSEN))]),
        effect("new_combat_defender", target=CREATED))

    yield "card_event_code_talkers", dual(friends, enemies, effect("swap_control", first=CHOSEN, second=second),
        swap_control=True)
    yield "card_event_red_sea_flotilla", deploy(stat("defense", own_hq, 2), hit(CHOSEN, 2),
        required=query("any", "board"), combat={"discount_with_hq_lead": 1})
    yield "card_event_raiding_group", deploy(effect("select_card",
        pool=["card_unit_2nd_raiding_brigade", "card_unit_demons_of_tanba", "card_unit_giretsu"],
        effects=[effect("create_selected", side="friendly", zone="hand")]), hit(own_hq, 3))
    yield "card_unit_1st_transvaal", dict(auras=[{"target": all_friends,
        "attack": number("distinct_definitions", query=board("friendly", faction="Neutral"))}])

    hq_defense = num("defense", own_hq)
    own_hq_ahead = le(21, hq_defense)
    stance = when(own_hq_ahead,
        effect("sourced_attack", target=SOURCE, amount=2),
        effect("keyword", target=SOURCE, keyword="fury", enabled=True),
        otherwise=[effect("sourced_attack", target=SOURCE, amount=0, remove=True),
                   effect("keyword", target=SOURCE, keyword="fury", enabled=False)])
    yield "card_unit_1st_canadian_parachute", dict(effects=[
        trigger("enter_play", stance), trigger("reset", stance),
        trigger("other_gained_defense", when(subject(own_hq_query), stance), active_in="board"),
        trigger("other_damage", when(subject(own_hq_query), stance), active_in="board"),
    ])
    yield "card_unit_demons_of_tanba", dict(auras=[{"target": SOURCE,
        "attack": number("multiply", left=-1, right=hq_defense)}])
    yield "card_unit_ki_48_lily", dict(auras=[{"target": SOURCE, "attack": 0, "operation": -2,
        "condition": condition("any", query=board("friendly", kind="fighter", unrevealed_covert=False))}],
        combat={"damage_factor": number("if_less", left=0,
            right=number("count", query=board("friendly", kind="fighter", unrevealed_covert=False)), yes=2, no=1)})
    yield "card_unit_niigata_regiment", dict(auras=[{"target": all_units("friendly", "support", air_only=True),
        "attack": 0, "protects_against_ground": True}])
    air_with_defense = all_units("friendly", air_only=True, min_defense_expr=3, unrevealed_covert=False)
    yield "card_unit_usaaf_spitfire_v", dict(auras=[{"target": air_with_defense, "attack": 0, "blitz": True}])
    yield "card_unit_casu_inv", dict(auras=[{"target": air_with_defense, "attack": 1, "operation": -1}])
    yield "card_unit_asahikawa_regiment", dict(effects=[finish(
        effect("set_stat", target=own_hq, stat="defense", value=number("starting_hq_defense", side="friendly")))])
    yield "card_unit_172nd_rifle_regiment", dict(**on("other_damage",
        when(all_(subject(own_hq_query), matching(instigator, query("friendly", "any"))),
            stat("defense", own_hq, 1), stat("defense", SOURCE, 1)), active_in="board"),
        combat={"damage_uses_defense": True})
    yield "card_unit_debrecen_division", dict(combat={"caps_unit_damage_at_printed_attack": True})

    yield "card_unit_the_steelbacks", on("before_other_played_from_hand",
        when(all_(subject(query("enemy", "any", kind="order", countermeasure=False)),
            neg(equals(memorized("steelbacks_turn"), own_turn))),
            memo("steelbacks_turn", own_turn), effect("cancel_card_effect")), active_in="board")
    yield "card_unit_580_infantry_regiment", on("before_fight",
        when(subject(friends), *buff(SUBJECT, 2, 2)), when(matching(CHOSEN, friends), *buff(CHOSEN, 2, 2)),
        active_in="board")
    yield "card_unit_90_grenadier", on("other_death",
        when(all_(subject(board("enemy", "discard")), equals(number("event_combat_damage"), 1),
                  neg(equals(memorized("grenadier_turn"), own_turn))),
            memo("grenadier_turn", own_turn), muster("unit_tiger_i")), active_in="board")
    def polish_damage(to, amount):
        return when(matching(to, query("friendly", "any")), hit(own_hq, amount),
            otherwise=[when(matching(to, query("enemy", "any")), hit(enemy_hq, amount))])
    yield "card_unit_polish_m3_stuart", dict(effects=[
        trigger("other_played_from_hand", polish_damage(SUBJECT, num("total_kredit_cost", SUBJECT)), active_in="board"),
        trigger("countermeasure_triggered", polish_damage(SUBJECT, num("total_kredit_cost", SUBJECT)), active_in="board"),
    ])

    discard_drawn = lambda key, *effects: grant({"kind": "created_all"}, key,
        trigger("end_turn", when(matching({"kind": "giver"}, board("friendly")), *effects),
            active_in="hand", turn_side="friendly"))
    yield "card_unit_blenheim_mk_iv_fin", dict(effects=[
        trigger("after_attack", draw(), discard_drawn("blenheim_draw", effect("discard_cards", target=SOURCE))),
        trigger("other_after_attack", when(subject(board("friendly", faction="Finland")),
            draw(), discard_drawn("blenheim_draw", effect("discard_cards", target=SOURCE))), active_in="board"),
    ])
    yield "card_unit_23rd_infantry_brigade", deploy(draw(2), discard_drawn("23rd_draw",
        when(le(11, hq_defense), effect("discard_cards", target=SOURCE))))

    own_deck = target("random", board("friendly", "deck", registration_order=True))
    foe_deck = target("random", board("enemy", "deck", registration_order=True))
    first_muster = {"kind": "id", "value": memorized("chance_own_unit")}
    yield "card_event_chance_encounter", deploy(
        effect("muster_copy", target=own_deck, side="friendly"),
        memo("chance_own_unit", None),
        when(exists(CREATED), memo("chance_own_unit", num("card_id", CREATED))),
        effect("muster_copy", target=foe_deck, side="enemy"),
        when(all_(le(1, memorized("chance_own_unit")), exists(CREATED)),
             effect("fight_as", dealer=first_muster, target=CREATED)),
        memo("chance_own_unit", None))

    # Candidate order uses the established static pool order, with Call to Arms additions.
    # The new client's runtime registration order remains a separate replay verification point.
    neutral_pool = ["card_unit_neutral_battalion", "card_unit_neutral_force",
                    "card_unit_neutral_guard", "card_unit_routed_troops"]
    spitfire_pool = ["card_unit_spitfire", "card_unit_spitfire_v", "card_unit_seafire_xv",
                     "card_unit_spitfire_mk_v_pol", "card_unit_usaaf_spitfire_v"]
    for name, pool, callback in (
        ("card_unit_1er_spahis_marocains", neutral_pool, "other_gained_defense"),
        ("card_unit_saucy_sixth", spitfire_pool, "before_other_gain_defense"),
    ):
        yield name, on(callback, when(
            all_(subject(own_hq_query), neg(equals(memorized("muster_turn"), own_turn))),
            memo("muster_turn", own_turn), effect("create_random", muster=True, side="friendly",
                zone="support", units_only=True, pool=pool)), active_in="board")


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
