"""Build a reviewed supplement for cards outside the numbered training sets."""

import argparse
from collections import Counter
from hashlib import sha256
from pathlib import Path
import re
import subprocess

from bpir_training_base import (
    AIR, BOUND, CREATED, GROUND, INSTIGATOR, all_units, board, breakthrough_recipes,
    brothers_in_arms_recipes, buff, create, definition, deploy, draw, fresh_copy, heal,
    matching, naval_warfare_recipes, on, references, stat, static_pool, subject, vanilla,
)
from bpir_training_batch import KINDS, lower, read_json, RULES_PATH, write_json
from bpir_training_pack import CHOSEN, ROOT, SOURCE, SUBJECT, condition, effect, equals, number, query, remember, target, trigger, when


HASHES = Path(__file__).with_name("bpir_training_remaining_hashes.json")
SAVED = {"kind": "saved"}


def remaining_recipes(catalog, order):
    allies = board("friendly", unrevealed_covert=False)
    enemies = board("enemy", unrevealed_covert=False)
    units = board(unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    any_enemy = query("enemy", "board", unrevealed_covert=False)
    first = equals(number("choose_one"), 0)
    hit = lambda card, amount: effect("damage", target=card, amount=amount)
    kill = lambda card: effect("destroy", target=card)
    draw_card = lambda card: effect("draw_cards", target=card)
    draw_enemy = effect("draw", side="enemy", count=1)
    count = lambda q: number("count", query=q)
    negate = lambda v: number("multiply", left=-1, right=v)
    no = lambda test: condition("not", condition=test)
    both = lambda *tests: condition("and", conditions=list(tests))
    min_value = lambda value, minimum: condition("less_or_equal", left=minimum, right=value)
    with_card = lambda to, *steps: effect("bind", target=to, effects=list(steps))

    bombers = board("friendly", "hand", kind="bomber")
    yield "card_event_bomber_cost", deploy(effect("kredit_cost", target=target("random", bombers | {
        "extreme_cost": "costliest", "printed_cost_extreme": True}), amount=negate(number("slots", side="friendly"))),
        play_requirement=condition("any", query=bombers))
    cheap_bombers = bombers | {"max_total_cost": 3}
    yield "card_event_bombing_run", deploy(effect("hand_target", query=cheap_bombers, effects=[
        remember("bombing_run_attack", number("attack", target=SAVED)), effect("discard_cards", target=SAVED),
        hit(enemy_hq, number("memory", target=SOURCE, key="bombing_run_attack")), remember("bombing_run_attack", None),
    ]), play_requirement=condition("any", query=cheap_bombers))
    yield "card_event_carrier_support", deploy(kill(CHOSEN), required=enemies | {
        "max_attack_expr": number("if_less", left=count(allies | {"kinds": AIR}), right=1, yes=2, no=3)})
    yield "card_event_dogfight_usa", deploy(when(first, *buff(CHOSEN, 3, 3), otherwise=[hit(CHOSEN, 6)]),
        required=units | {"kind": "fighter"}, choose_one_count=2)
    yield "card_event_flank_attack_sov", deploy(when(first, create("unit_214th_amur"), otherwise=[create("unit_t_34")]), choose_one_count=2)
    yield "card_event_for_our_freedom", deploy(*buff(CHOSEN, 2, 2), with_card(CHOSEN,
        *buff(target("all", allies | {"same_faction_as_bound": True, "exclude_chosen": True}), 1, 1)), required=units)
    yield "card_event_french_promo2", deploy(*buff(CHOSEN, 2, 2), effect("pin", target=CHOSEN), required=units)
    top_unit = target("first", board("friendly", "deck", deck_order=True))
    yield "card_event_inspired_tactics", deploy(with_card(top_unit, fresh_copy(BOUND, "support", give_blitz=True),
        when(condition("exists", target=CREATED), effect("hq_attack_rule", target=CREATED, enabled=False),
            effect("discard_deck_cards", target=BOUND))))
    armed = min_value(number("countermeasure_active", target=SOURCE), 1)
    yield "card_event_last_ditch", dict(combat={"countermeasure": True}, effects=[trigger("other_death", when(armed,
        when(both(subject(board("friendly", "any")), matching(INSTIGATOR, enemies)),
            effect("trigger_countermeasure", target=SOURCE, instigator=INSTIGATOR), kill(INSTIGATOR))), active_in="hand")])
    yield "card_event_ruthless_planning", deploy(kill(CHOSEN), draw_card(target("random", board("friendly", "deck",
        has_destruction=True, deck_order=True))), required=allies)
    yield "card_event_secret_service", deploy(effect("grant_ability", target=CHOSEN, key="secret_service", bindings=[
        trigger("other_played_from_hand", when(subject(query("friendly", "any", intel=True)), hit(target("random", any_enemy), 1)),
            active_in="board")]), required=allies)
    soviet_pool = static_pool(catalog, order, "card_event_soviet_promo3", "Soviet", KINDS - {"order"}, 99)
    yield "card_event_soviet_promo3", deploy(effect("spawn_static_choices", pools=[soviet_pool] * 3,
        count=number("if_less", left=number("choose_one"), right=1, yes=1, no=3),
        place_beside_headquarters=True, damage_headquarters=True), choose_one_count=2)
    yield "card_event_top_deck_play_test", deploy(with_card(target("first", query("friendly", "deck", deck_order=True)),
        draw_card(BOUND), when(matching(BOUND, board("friendly", "hand")), effect("play_free", target=BOUND, zone="support"))))
    all_board = target("all", units)
    yield "card_event_usa_promo2", deploy(effect("strip_protection", target=all_board, preserve_guard=True),
        effect("remove_destruction", target=all_board),
        effect("set_stat", target=all_board, stat="attack", value=1),
        effect("set_stat", target=all_board, stat="defense", value=1, set_maximum=True))
    yield "card_unit_110th_infantry_regiment", deploy(hit(CHOSEN, 2), required=units, optional=True) | {
        "effects": [trigger("deploy", hit(CHOSEN, 2)), trigger("death", stat("defense", enemy_hq, 4))]}
    yield "card_unit_1st_pulk_piechoty", on("other_played_from_hand", when(subject(query("enemy", "any", played_card_seen=True)),
        hit(target("random", any_enemy), 2)), active_in="board")
    yield "card_unit_211th_basargino", on("other_discarded", when(subject(query("friendly", "any")),
        stat("attack", SOURCE, 2)), active_in="board")
    yield "card_unit_britain_promo1", on("after_attack", when(subject(query("enemy", "board", kind="hq")),
        hit(enemy_hq, 2)), active_in="board")
    yield "card_unit_jager_regiment_75", deploy(effect("retreat", target=CHOSEN), required=board("enemy", "front", unrevealed_covert=False), optional=True)
    yield "card_unit_japan_promo1", deploy(hit(own_hq, count(query("friendly", "deck", not_faction="Japan"))))
    yield "card_unit_m1_240mm_howitzer", on("operation_completed", when(equals(number("card_id", target=SUBJECT), number("card_id", target=SOURCE)),
        effect("operation_cost", target=SOURCE, amount=-1)), active_in="board")
    yield "card_unit_royal_sussex", dict(effects=[trigger("other_after_attack", when(subject(allies | {"faction": "Britain", "min_attack": 1, "max_attack": 1}),
        hit(enemy_hq, 2)), active_in="board"), trigger("after_attack", when(equals(number("attack", target=SUBJECT), 1), hit(enemy_hq, 2)))])
    yield "card_unit_soviet_promo1", dict(combat={"discounts_strong_soviet_units": True})
    yield "card_unit_usa_promo1", deploy(effect("create_in_deck", card="card_unit_32nd_infantry_regiment", side="friendly", count=1, random_position=True))

    yield "card_event_compromise", deploy(when(first, draw(), stat("defense", own_hq, 3), otherwise=[
        effect("repeat", count=2, effects=[draw(), stat("defense", own_hq, 3), draw_enemy, stat("defense", enemy_hq, 3)])]), choose_one_count=2)
    yield "card_event_convoy_attack", deploy(effect("random_branch", branches=[[], [hit(CHOSEN, 1)], [hit(CHOSEN, 2)]], direct_stream=True),
        required=query("any", "board", unrevealed_covert=False))
    yield "card_event_depot_raid", deploy(effect("return_to_hand", target=CHOSEN), effect("salvage", target=CHOSEN), required=enemies)
    yield "card_event_friendly_fire_fin", dict(combat={"countermeasure": True, "redirects_enemy_attack_damage": True})
    yield "card_unit_185th_folgore_cov", dict(combat={"starter_side_surcharge": True})
    yield "card_unit_1er_regiment_etranger", deploy(when(first, effect("grant_blitz", target=SOURCE), draw(), otherwise=[
        effect("grant_guard", target=SOURCE), stat("defense", own_hq, 4)]), choose_one_count=2)
    yield "card_unit_51e_regiment", deploy(when(first, stat("attack", SOURCE, 3), effect("grant_blitz", target=SOURCE), otherwise=[
        stat("defense", SOURCE, 3), effect("grant_guard", target=SOURCE)]), choose_one_count=2)
    yield "card_unit_5r_chasseurs", deploy(effect("advance_units", target=CHOSEN, forced=True),
        required=board("friendly", "support", unrevealed_covert=False), optional=True)
    yield "card_unit_infantry_regiment_2", on("other_damage", when(matching(INSTIGATOR, allies | {"salvaged": True}),
        when(subject(enemies), kill(SUBJECT))), active_in="board")
    yield "card_unit_m13_40", deploy(when(condition("any", query=allies | {"kind": "infantry"}), effect("grant_blitz", target=SOURCE)))
    yield "card_unit_39th_infantry_regiment", deploy(when(condition("any", query=board("enemy", "front")), effect("grant_blitz", target=SOURCE)))
    yield "card_unit_8th_cavalry_regiment_blank", dict(combat={"protect_headquarters_on_own_turn": True})
    yield "card_unit_95th_rifles_blank", deploy(hit(own_hq, 1))
    yield "card_unit_jazz_band", dict(combat={"boosts_friendly_unit_damage": True})
    yield "card_unit_superman", deploy(effect("convert", target=target("all", query("any", "hand", absolute_side="left",
        hand_order=True, limit=3)), card="card_unit_light_infantry"), required=units, optional=True,
        combat={"boosts_all_order_damage": True})
    yield "card_event_resistance", deploy(when(first, hit(own_hq, 1), otherwise=[effect("discard_top", side="friendly", count=1)]), choose_one_count=2)
    yield "card_event_from_the_people_tut", deploy(hit(CHOSEN, 4), required=units)
    yield "card_event_precision_strike_tut", deploy(hit(CHOSEN, 2), required=units)
    yield "card_event_gunship_assault_tut", deploy(hit(CHOSEN, 2), required=query("enemy", "support", unrevealed_covert=False))
    yield "card_event_usace_tut", deploy(*buff(CHOSEN, 1, 2), required=units | {"kinds": GROUND})
    yield "card_unit_13th_rifle_regiment", on("death", effect("create_random", side="friendly", zone="hand",
        pool=static_pool(catalog, order, "card_unit_13th_rifle_regiment", "Soviet", {"infantry"}, 99)))
    unit_kinds = KINDS - {"order"}
    factions = {card["faction"] for card in catalog.values() if card["faction"]}
    for name, delta, kinds, target_kinds, faction, give_blitz in (
        ("card_event_ural_factories", 1, unit_kinds, None, None, False),
        ("card_event_red_banner", 2, unit_kinds, None, None, False),
        ("card_event_refit", 3, {"tank"}, ["tank"], None, False),
        ("card_event_stand_together_brothers", 0, {"tank"}, ["infantry"], "Soviet", True),
        ("card_event_ural_factories_cam1", 1, unit_kinds, None, None, False),
    ):
        eligible = {card for nation in ([faction] if faction else factions)
                    for card in static_pool(catalog, order, name, nation, kinds, 99)
                    if catalog[card]["raw"].get("kredits", 0) >= delta}
        replacement = dict(pool=[card for card in order if card in eligible], cost_delta=delta)
        if faction:
            replacement["faction"] = faction
        required = allies | {"replacement": replacement}
        if target_kinds:
            required["kinds"] = target_kinds
        yield name, deploy(effect("replace_from_static_pool", target=CHOSEN, replacement=replacement, give_blitz=give_blitz), required=required)
    radar_pool = static_pool(catalog, order, "card_event_radar_alert", "Britain", AIR, 99)
    yield "card_event_radar_alert", dict(combat={"countermeasure": True}, effects=[trigger("other_played_from_hand",
        when(armed, when(subject(board("enemy", "any")), effect("radar_alert", pool=radar_pool, target=SUBJECT))), active_in="hand")])
    infantry_pool = static_pool(catalog, order, "card_event_seaborne_invasion", "USA", {"infantry"}, 99)
    attacks = {catalog[card]["raw"].get("attack", 0) for card in infantry_pool}
    infantry_pool = [card for card in infantry_pool if 6 - catalog[card]["raw"].get("attack", 0) in attacks]
    enemy_front = board("enemy", "front", unrevealed_covert=False)
    yield "card_event_seaborne_invasion", deploy(effect("retreat", target=target("all", enemy_front)),
        when(no(condition("any", query=board("enemy", "front"))), effect("spawn_static_attack_pair", pool=infantry_pool, total=6)))
    mass_pool = static_pool(catalog, order, "card_event_mass_deployment", "USA", unit_kinds, 24)
    combinations = [dict(slots=int(slots), choices=choices) for slots, choices in
                    read_json(ROOT / "tools/research/kreditCombinationsUSUnits.json").items()]
    yield "card_event_mass_deployment", deploy(effect("spawn_static_cost_combination", pool=mass_pool, combinations=combinations))

    sources = ((breakthrough_recipes, "card_event_allied_research_effort"),
               (brothers_in_arms_recipes, "card_unit_kokuras_sword"),
               (naval_warfare_recipes, "card_event_harass"))
    for recipes, name in sources:
        yield name, dict(recipes(catalog, order))[name.removeprefix("card_")]

    yield from special_recipes(catalog, order)


def special_recipes(catalog, order):
    units = board(unrevealed_covert=False)
    friends = board("friendly", unrevealed_covert=False)
    enemies = board("enemy", unrevealed_covert=False)
    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    count = lambda q: number("count", query=q)
    hit = lambda card, amount: effect("damage", target=card, amount=amount)
    kill = lambda card: effect("destroy", target=card)
    with_card = lambda to, *steps: effect("bind", target=to, effects=list(steps))
    deck = lambda **filters: query("friendly", "deck", deck_order=True, **filters)
    choose = lambda pool: effect("sample_cards", pool=pool, count=3,
        effects=[effect("create_selected", side="friendly", zone="hand")])

    for name, faction in (("heroes_of_the_soviet_union", "Soviet"), ("soul_of_old_japan", "Japan"),
                          ("heroes_of_the_soviet_union_skirm", "Soviet"), ("soul_of_old_japan_skirm", "Japan"),
                          ("reich_defenders", "Germany")):
        card = "card_event_" + name
        pool = static_pool(catalog, order, card, faction, KINDS - {"order"}, 99)
        yield card, deploy(choose([candidate for candidate in pool if catalog[candidate]["rarity"] == "Unique"]))
    yield "card_event_espionage_skirm", deploy(effect("repeat", count=2, effects=[
        with_card(target("random", query("enemy", "hand")), fresh_copy(BOUND))]))
    yield "card_event_lost_cause_skirm", deploy(effect("take_control", target=CHOSEN),
        required=enemies | {"max_total_cost": 3, "capturable": True})
    foreign_pool = {card for faction in {d["faction"] for d in catalog.values()}
                    for card in static_pool(catalog, order, "card_event_foreign_support_skirm", faction, KINDS - {"order"}, 3)}
    yield "card_event_foreign_support_skirm", deploy(effect("spawn_static_choices", count=3, pools=[[
        card for card in order if card in foreign_pool and catalog[card]["raw"].get("kredits", 0) == value] for value in (1, 2, 3)]))

    yield "card_event_campaign_alamein1_iron_fist", dict(targeting=enemies, effects=[
        trigger("deploy", effect("retreat", target=CHOSEN), remember("iron_fist_turn", number("turn"))),
        trigger("end_turn", when(equals(number("memory", target=SOURCE, key="iron_fist_turn"), number("turn")), heal(target("all", friends))), active_in="discard")])
    yield "card_event_campaign_alamein1_through_the_wire", deploy(effect("lose_guard", target=CHOSEN),
        *buff(all_units("friendly", faction="Italy", unrevealed_covert=False), 1, 1), required=enemies)
    pin_immunity = "cantBePinned"
    yield "card_event_campaign_alamein3_riding_the_storm", dict(effects=[
            trigger("deploy", effect("unpin", target=target("all", friends)), effect("grant_ability", target=target("all", friends),
                key=pin_immunity, bindings=[]), remember("riding_the_storm_turn", number("turn"))),
            trigger("end_turn", when(equals(number("memory", target=SOURCE, key="riding_the_storm_turn"), number("turn")),
                effect("remove_ability", target=all_units("friendly", "any", has_granted_ability=pin_immunity), key=pin_immunity)), active_in="discard")])
    italian_hand = board("friendly", "hand", faction="Italy")
    yield "card_event_campaign_alamein3_spring_the_reserves", dict(effects=[trigger("deploy",
        effect("for_each", query=italian_hand, effects=[effect("sourced_kredit_cost", target=BOUND,
            amount=number("multiply", left=-1, right=number("total_kredit_cost", target=BOUND)))]),
        remember("spring_reserves_turn", number("turn"))),
        trigger("end_turn", when(equals(number("memory", target=SOURCE, key="spring_reserves_turn"), number("turn")),
            effect("sourced_kredit_cost", target=all_units("friendly", "any"), amount=0, remove=True)), active_in="discard")])
    yield "card_event_campaign_frostbite", deploy(hit(CHOSEN, 1), required=enemies | {"kinds": GROUND})
    yield "card_event_campaign_guadalcanal2_base_defense", dict(effects=[
        trigger("deploy", stat("defense", own_hq, 4), effect("grant_smokescreen", target=own_hq)),
        trigger("start_turn", effect("strip_protection", target=own_hq, smoke_only=True), active_in="discard", turn_side="friendly")])
    yield "card_event_campaign_guadalcanal2_coastal_raid", deploy(hit(CHOSEN, 3), required=units)
    yield "card_event_campaign_guadalcanal2_naval_patrol", deploy(remember("campaign_naval_patrol", 1))
    dauntless = target("random", deck(card="card_unit_sbd3_dauntless_cam1"))
    yield "card_event_campaign_guadalcanal4_bomber_runway", deploy(with_card(dauntless, effect("draw_cards", target=BOUND),
        effect("kredit_cost", target=BOUND, amount=-1)))
    marine_patrol = "campaign_marine_patrol"
    change_op = lambda card: effect("sourced_operation_cost", target=card, amount=1)
    yield "card_event_campaign_guadalcanal4_marine_patrols", dict(effects=[trigger("deploy", remember(marine_patrol, 1),
        change_op(target("all", enemies))), trigger("other_enter_play", when(equals(number("memory", target=SOURCE, key=marine_patrol), 1),
            when(subject(enemies), change_op(SUBJECT))), active_in="discard")])
    yield "card_event_campaign_guadalcanal4_naval_blockade", deploy(effect("discard_cards", target=all_units("enemy", "hand")))
    yield "card_event_campaign_moscow1_retreat", deploy(effect("remove", target=CHOSEN),
        effect("pin", target=target("random", enemies | {"pinnable_only": True})), required=friends)
    yield "card_event_campaign_moscow3_charge", deploy(kill(CHOSEN), kill(target("random", enemies)), required=friends)
    yield "card_event_campaign_moscow3_forward_press", deploy(hit(CHOSEN, count(friends)), required=units)
    yield "card_event_campaign_moscow3_toe_to_toe", deploy(hit(CHOSEN, number("highest_attack", query=friends)), required=units)
    yield "card_event_campaign_tunis1_blade_force_arrives", deploy(hit(all_units("enemy", kinds=AIR, unrevealed_covert=False), 2))
    yield "card_event_campaign_tunis1_commando_raid", deploy(effect("pin", target=target("all", enemies)),
        effect("move_to_top_of_deck", target=target("random", query("enemy", "hand"))))
    yield "card_event_campaign_tunis1_french_reinforcement", deploy(create("unit_ii_rmt", "hand"),
        effect("mark_hand_seen", target=CREATED), effect("kredit_cost", target=CREATED, amount=5, set=True))
    yield "card_event_campaign_tunis3_counterattack", deploy(kill(target("random", board("enemy", "front", unrevealed_covert=False))))
    yield "card_event_campaign_tunis3_french_artillery", deploy(create("unit_french_75", give_blitz=True))
    yield "card_event_campaign_tunis3_supply_intercepted", deploy(effect("gameplay_rule", side="enemy", restriction="no_start_draw", enabled=True),
        effect("schedule", turns=6, effects=[effect("gameplay_rule", side="enemy", restriction="no_start_draw", enabled=False)]))

    available_campaign = {d["id"]: d for d in read_json(ROOT / "engine/data/pack-campaign.json")["cards"]}
    for short in (
        "event_assault_cam1", "event_bloody_sickle_cam1", "event_combined_arms_cam1", "event_desert_push_cam1",
        "event_joint_operation_cam1", "event_reinforcements_cam1", "event_reserves_cam1", "event_sneak_maneuver_cam1",
        "event_supply_shipment_cam1", "event_unity_is_strength_cam1", "unit_10th_guards_regiment_cam1",
        "unit_164th_infantry_regiment_cam1", "unit_321st_rifles_cam1", "unit_33rd_livorno_cam1",
        "unit_361_light_regiment_cam1", "unit_3_fallschirmjager_cam1", "unit_7th_regiment_cam1", "unit_84th_infantry_cam1",
        "unit_b_25h_cam1", "unit_m3_stuart_cam1", "unit_panzer_35_t_cam1", "unit_sally_cam1", "unit_valentine_mk_iii_cam1",
    ):
        name = "card_" + short
        yield name, {key: value for key, value in available_campaign[name].items() if key in (
            "combat", "effects", "targeting", "targeting_optional", "choice_targets", "choose_one_count", "auras")}
    yield "card_event_naval_bombardment_cam1", deploy(effect("return_to_hand", target=CHOSEN), required=units,
        combat={"discount_enemy_frontline": 2})
    aimed_at_this = condition("and", conditions=[condition("exists", target=CHOSEN),
        equals(number("card_id", target=CHOSEN), number("card_id", target=SOURCE))])
    yield "card_unit_1005th_rifles_cam1", on("before_other_played_from_hand", when(subject(query("enemy", "any", kind="order")),
        when(aimed_at_this, draw())), active_in="board")
    yield "card_unit_48e_regiment_cam1", dict(combat={"mobilize": True, "guard_without_mobilize": True})
    yield "card_unit_f4f_wildcat_cam1", dict(effects=[trigger("enter_play", effect("grant_smokescreen", target=own_hq)),
        trigger("leave_board", effect("strip_protection", target=own_hq, smoke_only=True))])
    yield "card_unit_katyusha_cam1", on("after_attack", effect("random_branch", branches=[[], [hit(SUBJECT, 1)]], direct_stream=True), active_in="board")
    yield "card_unit_t19_howitzer_cam1", dict(effects=[
        trigger("before_attack", when(subject(units | {"guard_only": True}), remember("t19_guard_id", number("card_id", target=SUBJECT)),
            effect("lose_guard", target=SUBJECT))),
        trigger("end_turn", effect("grant_guard", target={"kind": "id", "value": number("memory", target=SOURCE, key="t19_guard_id")}),
            remember("t19_guard_id", None), active_in="any")])
    for name in ("unit_t_34_cam1", "unit_panzer_iv_g_cam1", "unit_marines_cam1", "unit_30th_regiment_cam1",
                 "unit_bt_7_cam1", "unit_f4f_3_wildcat_cam1", "unit_sbd3_dauntless_cam1"):
        # Their active effects are enabled by campaign upgrades, which training does not grant.
        yield "card_" + name, {}


def loaded_definitions(skip_pack):
    source = (ROOT / "src/ai.rs").read_text(encoding="utf-8")
    loaded = re.findall(r'include_str!\("\.\./engine/data/((?:training-|pack-full)[^\"]*\.json)"\)', source)
    return {d["id"]: d for file in loaded if file != skip_pack
            for d in read_json(ROOT / "engine/data" / file)["cards"]}


def build(bpir, assets, output, report_path):
    catalog = {d["id"]: d for d in read_json(ROOT / "local-data/training_cards.json")}
    codes = {d["card"]: d["deck_code_id"] for d in read_json(ROOT / "local-data/deckCodeIDsTable2.json")}
    campaign = {d["id"]: d for d in read_json(ROOT / "engine/data/pack-campaign.json")["cards"]}
    loaded = loaded_definitions("training-remaining.json")
    plans = dict(remaining_recipes(catalog, read_json(ROOT / "local-data/client_static_order.json")))
    rules = read_json(RULES_PATH)
    hashes = read_json(HASHES)
    asset_paths = {p.stem: p for p in sorted(assets.rglob("card_*.uasset"))}
    imported, report = {}, {}
    for name in sorted(catalog.keys() - loaded.keys()):
        card = catalog[name]
        path = asset_paths.get(name)
        row = report[name] = {"title": card["name"], "card_set": card["cardSet"], "code": codes.get(name),
            "asset": path.relative_to(assets).as_posix() if path else None, "status": "needs review"}
        if name in campaign:
            row["campaign_definition"] = True
        if card["type"] == "wildcard":
            row["status"] = "collection item"
            continue
        if name.startswith("card_sideeffect_holder_"):
            row["status"] = "engine event holder"
            continue
        if card["type"] == "location" and name in campaign:
            row["status"] = "campaign headquarters"
            continue
        if card["type"] == "location" and name in {"card_location_brawl_history", "card_brawl_history_card", "card_location_special_event"}:
            row["status"] = "mode display card"
            continue
        if card["type"] == "location" and "unlock" in name:
            row["status"] = "tutorial headquarters needs mode scripting"
            continue
        if name == "card_brawl_test1":
            row["status"] = "brawl event dispatcher needs mode scripting"
            continue
        if name in {"card_location_usa_scen5_galloping", "card_location_usa_scen5_seahorse"}:
            row["status"] = "campaign objective needs secondary locations"
            continue
        if not path:
            row["status"] = "missing asset"
            continue
        spec = plans.get(name)
        if spec is not None:
            if sha256(path.read_bytes() + path.with_suffix(".uexp").read_bytes()).hexdigest() != hashes.get(name):
                row["status"] = "asset fingerprint differs"
                continue
        elif card["type"] in KINDS:
            cpp = subprocess.check_output([bpir, "cpp", path], encoding="utf-8")
            if vanilla(card, cpp):
                spec = {}
            else:
                _, lowered = lower(cpp, card, rules)
                if lowered:
                    binding, extra = lowered
                    spec = {"effects": [binding], **extra}
        if spec is None:
            continue
        check = subprocess.check_output([bpir, "check", path], encoding="utf-8")
        if not re.search(r"checked \d+ functions: 0 errors, 0 warnings", check):
            row["status"] = "BPIR verification failed"
            continue
        imported[name] = definition(card, codes.get(name) or None, spec)
        row["status"] = "imported" if codes.get(name) else "imported without deck code"
    while True:
        available = loaded.keys() | imported.keys()
        unresolved = {name: sorted(set(references(card)) - available) for name, card in imported.items()}
        unresolved = {name: missing for name, missing in unresolved.items() if missing}
        if not unresolved:
            break
        for name, missing in unresolved.items():
            del imported[name]
            report[name].update(status="missing definitions", dependencies=missing)
    write_json(output, {"id": "training-remaining", "version": 1, "cards": list(imported.values())})
    write_json(report_path, report)
    print(dict(Counter(row["status"] for row in report.values())))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bpir", type=Path)
    parser.add_argument("assets", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--report", required=True, type=Path)
    args = parser.parse_args()
    build(args.bpir, args.assets, args.output, args.report)
