"""Lower reviewed BPIR2Cpp output for ordinary training into Headless bindings."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess

from bpir_training_card import convert_mi5


ROOT = Path(__file__).resolve().parents[1]
# SHA-256 of the .uasset followed by its .uexp for the reviewed client build.
REVIEWED = {
    "card_event_punish": "b7eef932e78840344042c1c8d84d6c54b2f1530a2b09fd02067eff8b3ac71a6b",
    "card_unit_lublin_r_xiii": "27cdfd59e6d0e60d2e01d4498dd019f5520e81f247d759b2a81bf925c80e0317",
    "card_event_dagger_has_struck": "fe9fe5026ea59462ca644a3259e7ed67d617f587d61d0439b29d7e25884c0424",
    "card_unit_yak_7": "86cd585624b414c3502d9784d212cc27ed987875a85751f586403749988b65a2",
    "card_unit_m3a3_honey_desert": "248c3ba2c4a8254127b0e880b02f67654471d50f5d9d042224897d8760627e89",
    "card_unit_mosquito_bomber": "e9b265c606cc25c514f2cf2a1f3735aeaa9bff240889f4a0daa0c5f5f3f97d40",
    "card_unit_mosquito_fighter": "53ce116519d702da68df9ec5b2e7d905d3d95052be18f5bd4eb5336da41cfbd4",
    "card_unit_middlesex_regiment": "9f4f06ecb94160f8e9bf304163c9ff3421b2a42ac73dbe9143902e63c31168c4",
    "card_unit_garrison": "cd3a757105154027138092cd26d7129da504819c2de30b524752528c9d86ebfd",
    "card_event_dilemma": "752460f6135508a3db8f382f1a7ee7b011cd15af4b6482a6bf2cf84e486cd102",
    "card_unit_queens_own": "b966ecdb49f7045f4675b9f41d098b16799ef076c9f1a978c467d94dc2ad87a3",
    "card_event_hms_belfast": "a9a5dcf78b4b452239474a1fd3373892aef84f6c1c0cd6fb359f29a9c3478a6d",
    "card_event_raid": "0752995cd735f7815261885ce6c5c7f338c910d07d8253785e72053ccbfe597b",
    "card_event_wave_after_wave": "e2a60ae7a9ba53be8a3070d06431a57dd53cab1988eb023bd15790f3a882821b",
    "card_unit_85_pioneer_company": "3093f3efc826fcff006a752112935da5edb88b311e2374e2cb5f51e7fdd1d1c0",
    "card_event_ultra": "10513ce66621c6656f4cba5ee5f5eeea8b7974ae5564e51c753bc4daabf97aaa",
    "card_event_hms_spectre": "ca8f092c29fcd7b635dbd75782d589d7451faeac45ed480208bd812bef019dd6",
    "card_event_dowding_system": "ffe3338252f673c43058eeff082d5630f2614af5686b59b64e3134c0b42a1ad9",
    "card_event_interception": "c2b244d886fc4537810a524112bd2049f7b9f6814fbad9cc101b52a371a9da55",
    "card_event_secret_operatives": "32355454fff5f01972be14c52ad464cff72c4d830fd76681d709a1abc5f456f1",
    "card_event_grounded": "13f353d991292dcd29f367a0c2fdf244189ffb94c6fae031798db5baa7183204",
    "card_event_monsoon_rot": "979def50e05ad1742f29c8c91fa4d4e242afa9dfbbf3e51bfe715c5bfa2b7227",
    "card_event_stiff_upper_lip": "e1a27dfb54c41fd1a3c72f980c7b0e26089f1f3d7fcab24369774bd7790bd4d3",
    "card_event_radar": "e638339173dd8d138bdfcacc300d57116926c59fc241c633fdba412b1e55f7af",
    "card_event_active_sonar": "01951eeec5a5010a71e5ccc5a9532071ce4ea82ded527fd61e13c12af8b5af9f",
    "card_unit_no_9_commando": "bc2d7bf424ac142f3c93dab49348631a9e0b4eda186346baf175cbbfc94b8002",
    "card_unit_frontier_force": "6b53c9d7cb3764635fc3a7e977aa50642ef3ca7e20cf59c2a33077d7fb196f3f",
    "card_unit_green_howards": "d9599cdb025747c03ad3eebe8439c5dc8e79e13a69d225085f116e21add57082",
    "card_unit_1st_gurkha_rifles": "dbf5063d886e7e525c5ba3de3ecae1fd20a172108ec59bd729720382d4d3b25c",
    "card_unit_185th_brigade": "713cf1ec1386ea95e376e68ea5ccd6dcfd9bb684b7ef23ed0c8481a6f8982620",
    "card_unit_2_pounder": "1cb19d46302c7abd80bdb61615f26cad6cffec144c3f81a4ef676a429254c603",
    "card_unit_6_pounder": "1ea49f8a3ec1147ba0f8466293d71fa6dc44d4864d8d6beffce3c13c33e8b28b",
    "card_unit_comet1": "eeb24a477957f441cedc6b22d26c30bbece7ee37015043b829ed36f71233c553",
    "card_unit_raf_mustang": "f972d5f705d68326cfa8685462889bd2739fead17ac0f945d854f2087455c25d",
    "card_event_royal_research": "88d22c33a27e0bc154040feb90324c078208fd42c79a36863956a49be728fd45",
    "card_event_expanded_royal_research": "3636aa75f268cc76bf65316140f339493b6cb5567ef74775b607075df6534174",
    "card_event_advanced_royal_research": "e79fbd05c98412ddc0da424a49c8202aad21fdd988ca80b2eed4702d6bddd261",
    "card_event_synthetic_rubber": "a3c358c11073cdcde630e0a1af756fa7f842c02dac78adfb357d1f43b89cd64e",
    "card_event_bletchley_park": "9f5b1c5a6f9ecb337837de38a65790c4d65788d8d050776900b3d892ff257a26",
    "card_event_naval_support": "96f226456e6f716c901eb4a25214d80b0b0ae44c45f60e5bb1c825ef829e2f88",
    "card_unit_coldstream_guards": "8f8271056dc6228aa9a9347f5a5df3223249575edd0a69f9017cb23bfaf2af2b",
    "card_event_the_land_girls": "a96f25a60031a9ab2ff358034227a94ba79508b03433d38aa86519097e41383f",
    "card_unit_meteor": "db0f849b045d50e07f16735049af35808abc6f1e7bb669df86fa40c806f91ecb",
    "card_unit_henschel_he_129": "f4683e3eb8028f15c8c5d2159ca28fd9ffd292ebf7954dfd4e838ad21bc7e9b7",
    "card_event_close_call": "13ae1f0a788c37d9448fcfec923a8f40c1d58c127a7fd294d70af7faee413432",
    "card_event_evasive_action": "fbbf7123ef552aca4865ed585f771c82d395d72050297c9dfce7fc05d948fd0f",
    "card_unit_slashers": "671ec47f77a43cc81c976c209eaf8387e7c4dbeced60612fbfeccc445fc31cf8",
}
SOURCE = {"kind": "source"}
SUBJECT = {"kind": "subject"}
CHOSEN = {"kind": "chosen"}


def query(side, area, **fields):
    return dict(side=side, area=area, **fields)


def target(kind, condition):
    return dict(kind=kind, query=condition)


def effect(op, **args):
    return dict(op=op, **args)


def trigger(on, *effects, **options):
    return dict(on=on, effects=list(effects), **options)


def condition(test, **args):
    return dict(test=test, **args)


def when(test, *effects, otherwise=()):
    return effect("if", condition=test, then=list(effects), otherwise=list(otherwise))


def number(expr, **args):
    return dict(expr=expr, **args)


def remember(key, value):
    return effect("memory", target=SOURCE, key=key, value=value)


def memory(key):
    return number("memory", target=SOURCE, key=key)


def equals(left, right):
    return condition("and", conditions=[
        condition("less_or_equal", left=left, right=right),
        condition("less_or_equal", left=right, right=left),
    ])


def move_to_deck():
    return effect("move_card", target=CHOSEN, zone="deck", reset=True, top=True)


def clear_cost(target):
    return effect("sourced_kredit_cost", target=target, amount=0, remove=True)


def replace_cost(target, amount):
    return [clear_cost(target), effect("sourced_kredit_cost", target=target, amount=amount)]


def checked_output(bpir, asset, markers):
    checksum = hashlib.sha256(asset.read_bytes() + asset.with_suffix(".uexp").read_bytes())
    if checksum.hexdigest() != REVIEWED[asset.stem]:
        raise ValueError(f"Unreviewed Blueprint revision: {asset}")
    subprocess.run([bpir, "check", asset], check=True)
    result = subprocess.run([bpir, "cpp", asset], check=True, capture_output=True,
                            encoding="utf-8").stdout
    for marker in markers:
        if marker not in result:
            raise ValueError(f"{asset.name}: expected BPIR construct {marker}")


def lower(bpir, assets, metadata, codes):
    def card(id, markers, *effects, combat=None, **extra):
        name = "card_" + id
        checked_output(bpir, assets[name], markers)
        definition = metadata[name]
        fields, flags = definition["raw"], definition["flags"]
        flags = {keyword: True for keyword in ("guard", "ambush", "fury", "smokescreen")
                 if flags.get(f"has{keyword.capitalize()}")}
        tags = definition["gameplayTags"] + ["rarity." + definition["rarity"]]
        if fields.get("isReserved"):
            tags.append("reserved")
        if definition["cardSet"] == "OnlySpawnable" or id in ("unit_garrison", "unit_mosquito_fighter"):
            tags.append("only_spawnable")
        if definition["type"] == "gotcha":
            flags["countermeasure"] = True
        flags.update(combat or {})
        result = dict(id=name, title=definition["name"], kind="order" if flags.get("countermeasure") else definition["type"],
                      faction=definition["faction"], native_code=codes[name], tags=tags,
                      attack=fields.get("attack", 0), defense=fields.get("defense", 0),
                      operation_cost=fields.get("operationCost", 0), cost=fields.get("kredits", 0),
                      blitz=definition["flags"].get("hasBlitz", False), effects=list(effects), **extra)
        if flags:
            result["combat"] = flags
        return result

    own_hq = target("first", query("friendly", "board", kind="hq"))
    enemy_hq = target("first", query("enemy", "board", kind="hq"))
    unit = query("any", "board", units_only=True)
    friendly_draw = condition("subject_matches", query=query("friendly", "hand"))

    yield convert_mi5(bpir, assets["card_event_mi_5"])
    yield card("unit_m3a3_honey_desert",
               ("OnOtherCardDrawnFromDeck", "EqualEqual_ByteByte", "IsLocatedOnBoard",
                '"GetLocationCardBySide"', '"ChangeDefense"'),
               trigger("other_drawn",
                       when(friendly_draw, effect("native_stat", target=own_hq, stat="defense", amount=1)),
                       active_in="board"))
    for form, next_form in (("bomber", "fighter"), ("fighter", "bomber")):
        counterpart = f"card_unit_mosquito_{next_form}"
        yield card(f"unit_mosquito_{form}",
                   ("OnEndOfTurn", "IsLocatedOnBoard", '"ConvertCard"', f'Name("{counterpart}")'),
                   trigger("end_turn", effect("convert", target=SOURCE, card=counterpart),
                           active_in="board", turn_side="any"))
    yield card("unit_middlesex_regiment", ('"SpawnCardInHandBySide"', 'Name("card_unit_garrison")'),
               trigger("deploy", effect("create", card="card_unit_garrison", side="friendly", zone="hand"),
                       effect("mark_hand_seen", target={"kind": "created"})))
    yield card("unit_garrison", ("OnAfterOtherCardAttacks", '"wasAttacked"', "OnStartOfTurn", '"DamageCard"'),
               trigger("after_defend", remember("wasAttacked", 1), active_in="board"),
               trigger("start_turn",
                       when(condition("memory_exists", target=SOURCE, key="wasAttacked"),
                            remember("wasAttacked", None),
                            otherwise=[effect("damage", target=enemy_hq, amount=1)])))
    yield card("event_dilemma", ("IsUnit", "getTotalAttack", "getTotalOperationCost",
                                 '"ChangeAttack"', '"ChangeOperationCost"'),
               trigger("deploy",
                       remember("attackBefore", number("attack", target=CHOSEN)),
                       effect("set_stat", target=CHOSEN, stat="attack",
                              value=number("operation", target=CHOSEN)),
                       effect("operation_base", target=CHOSEN, value=memory("attackBefore")),
                       remember("attackBefore", None)),
               targeting=unit)
    yield card("unit_queens_own", ("IsUnit", '"MoveCardToTopOfOwnersDeck"'),
               trigger("deploy", move_to_deck()), targeting=unit, targeting_optional=True)

    navy_on_top = condition("matches", target=target("first", query("friendly", "deck")),
                            query=query("friendly", "deck", tag="subtype.navy"))
    friendly_target = condition("matches", target=CHOSEN, query=query("friendly", "any"))
    shuffle_owner = when(friendly_target, effect("shuffle_deck", side="friendly"),
                         otherwise=[effect("shuffle_deck", side="enemy")])
    yield card("event_hms_belfast", ('"IsTopDeckNavy"', '"MoveCardToTopOfOwnersDeck"', '"ShuffleDeckBySide"'),
               trigger("deploy", when(navy_on_top, move_to_deck(), shuffle_owner, otherwise=[move_to_deck()])),
               targeting=unit)

    enemy_hand = query("enemy", "hand")
    all_enemy_hand = target("all", enemy_hand)
    raid_turn = equals(number("turn"), memory("affectedTurn"))
    raid_subject = when(raid_turn, when(condition("subject_matches", query=enemy_hand),
                                        *replace_cost(SUBJECT, 2)))
    yield card("event_raid", ("OnStartOfTurn", "OnEndOfTurn", "OnOtherCardReset",
                              "OnOtherCardDrawnFromDeck", "OnOtherCardSpawnedInHand", '"ChangeKreditCost"'),
               trigger("deploy", remember("affectedTurn", number("add", left=number("turn"), right=1))),
               trigger("start_turn", when(raid_turn, *replace_cost(all_enemy_hand, 2)),
                       turn_side="enemy", active_in="discard"),
               trigger("other_drawn", raid_subject, active_in="discard"),
               trigger("other_spawn_hand", raid_subject, active_in="discard"),
               trigger("other_reset", raid_subject, active_in="discard"),
               trigger("end_turn", when(raid_turn, clear_cost(all_enemy_hand),
                                        remember("affectedTurn", None)),
                       turn_side="enemy", active_in="discard"))

    orders_played = number("played_count", side="friendly", kind="order", this_turn=True)
    non_forecast_orders = dict(orders_played, without_tag="ability.forecast")
    all_enemy_units = target("all", query("enemy", "board", units_only=True))
    yield card("event_wave_after_wave",
               ("isSecondOrderThisTurn", "GetCardsPlayedThisTurn", "IsForecastCard",
                "IsOrder", '"DamageMultipleCards"'),
               trigger("deploy", when(equals(non_forecast_orders, 2),
                                      effect("damage", target=all_enemy_units, amount=4),
                                      otherwise=[effect("damage", target=all_enemy_units, amount=2)])))

    own_orders = query("friendly", "hand", kind="order")
    all_own_orders = target("all", own_orders)
    discount = replace_cost(all_own_orders, -1)
    discounted = condition("memory_exists", target=SOURCE, key="buffActive")
    new_order = when(discounted, when(condition("subject_matches", query=own_orders),
                                     *replace_cost(SUBJECT, -1)))
    end_discount = when(discounted, clear_cost(all_own_orders), remember("buffActive", None))
    yield card("unit_85_pioneer_company",
               ("anyOrderPlayedThisTurn", '"ApplyTheBuff"', '"RemoveTheBuff"',
                "OnOtherCardDrawnFromDeck", "OnOtherCardSpawnedInHand", '"ChangeKreditCost"'),
               trigger("start_turn", remember("buffActive", 1), *discount, active_in="board"),
               trigger("enter_play", when(equals(orders_played, 0), remember("buffActive", 1), *discount),
                       active_in="board", turn_side="friendly"),
               trigger("other_drawn", new_order, active_in="board"),
               trigger("other_spawn_hand", new_order, active_in="board"),
               trigger("other_played_from_hand",
                       when(condition("subject_matches", query=query("friendly", "any", kind="order")),
                            end_discount),
                       active_in="board"),
               trigger("leave_board", end_discount),
               trigger("end_turn", end_discount, active_in="board"))

    def draw(count):
        return effect("draw", side="friendly", count=count)

    def buff_defense(target_card, amount):
        return effect("native_stat", target=target_card, stat="defense", amount=amount)

    def subject_is(query_filter):
        return condition("subject_matches", query=query_filter)

    def stop_order(keep=False):
        return effect("trigger_countermeasure", target=SOURCE, stop_further_actions=True,
                      skip_discarding_order=keep)

    enemy_order = subject_is(query("enemy", "any", kind="order"))
    counter_order = ("OnOtherCardPlayedFromHand", "ShouldGotchaTrigger", "IsOrder", '"GotchaTriggered"')
    yield card("event_ultra", (*counter_order, '"DrawCardsFromDeckBySide"'),
               trigger("other_played_from_hand", when(enemy_order, stop_order(), draw(1)), active_in="hand"))
    yield card("event_hms_spectre", (*counter_order, '"ConvertCard"', 'Name("card_event_plan")'),
               trigger("other_played_from_hand", when(enemy_order, stop_order(keep=True),
                                                     effect("convert", target=SUBJECT, card="card_event_plan")),
                       active_in="hand"))
    yield card("event_dowding_system", (*counter_order, "getTotalKreditCost", "GreaterEqual_IntInt"),
               trigger("other_played_from_hand",
                       when(enemy_order, when(condition("less_or_equal", left=4,
                                                       right=number("total_kredit_cost", target=SUBJECT)),
                                               stop_order())),
                       active_in="hand"))
    for id, unit_only in (("event_interception", False), ("event_secret_operatives", True)):
        extra_effects = [buff_defense(CHOSEN, 2)] if unit_only else []
        markers = (*counter_order, 'IV("currentTarget")', "selectTargetOnPlayedFromHand")
        if unit_only:
            markers += ("IsUnit", '"ChangeDefense"')
        valid_target = condition("matches", target=CHOSEN, query=query("friendly", "board", units_only=unit_only))
        yield card(id, markers,
                   trigger("other_played_from_hand",
                           when(enemy_order, when(valid_target, stop_order(), *extra_effects)),
                           active_in="hand"))

    deployment_hook = ("OnBeforeOtherCardDeploymentTrigger", "ShouldGotchaTrigger",
                       '"GotchaTriggered"', "v_cancelDeploymentEffect")
    enemy_deployer = condition("subject_matches", query=query("enemy", "board", units_only=True))
    protected_unit = condition("matches", target=CHOSEN, query=query("friendly", "board", units_only=True))
    armed = condition("less_or_equal", left=1, right=number("countermeasure_active", target=SOURCE))
    cancel_deployment = [effect("trigger_countermeasure", target=SOURCE), effect("event_reply", value=1)]
    yield card("event_evasive_action", (*deployment_hook, "IsLocatedOnBoard", "IsUnit"),
               trigger("before_other_deployment", when(armed, when(enemy_deployer, *cancel_deployment)),
                       active_in="hand"))
    yield card("event_close_call", (*deployment_hook, "OnOtherCardPlayedFromHand", 'IV("currentTarget")',
                                    "IsOrder", "IsUnit"),
               trigger("other_played_from_hand", when(armed, when(enemy_order, when(protected_unit, stop_order()))),
                       active_in="hand"),
               trigger("before_other_deployment", when(armed, when(enemy_deployer,
                       when(protected_unit, *cancel_deployment))), active_in="hand"))

    create_garrison = effect("create", card="card_unit_garrison", side="friendly", zone="support",
                             position=number("add", left=number("position", target=own_hq), right=1))
    yield card("unit_slashers", ("OnSurvivedCombat", "OnOtherCardSurvivedCombat", '"SpawnCardOnBattlefield"',
                                 'Name("card_unit_garrison")', 'IV("locationNumber")'),
               trigger("survived_combat", create_garrison, active_in="board"),
               trigger("other_survived_combat", when(condition("subject_matches", query=query("friendly", "any")),
                       create_garrison), active_in="board"))

    enemy_units = query("enemy", "board", units_only=True)
    yield card("event_grounded", ("IsUnit", '"MoveCardToTopOfOwnersDeck"'),
               trigger("deploy", move_to_deck()), targeting=unit)
    yield card("event_monsoon_rot", ('"GetCardsOnBoardBySide"', '"ChangeDefense"'),
               trigger("deploy", effect("set_stat", target=all_enemy_units, stat="defense", value=1)))
    yield card("unit_no_9_commando", ("IsSameSideUnit", '"ChangeDefense"'),
               trigger("deploy", effect("set_stat", target=CHOSEN, stat="defense", value=1)),
               targeting=enemy_units, targeting_optional=True)
    yield card("event_stiff_upper_lip", ('IV("hasGuard")', '"DrawCardsFromDeckBySide"'),
               trigger("deploy", when(condition("any", query=query("friendly", "board", guard_only=True)),
                                      draw(2), otherwise=[draw(1)])))
    yield card("event_radar", ('"DrawCardsFromDeckBySide"', '"GetLocationCardBySide"', '"ChangeDefense"'),
               trigger("deploy", draw(1), buff_defense(own_hq, 4)))
    yield card("event_the_land_girls", ('"DrawCardsFromDeckBySide"',), trigger("deploy", draw(2)))
    yield card("event_active_sonar", ('"PinUnit"', '"GetCardsInHandBySide"', '"ChangeKreditCost"'),
               trigger("deploy", effect("pin", target=all_enemy_units),
                       effect("kredit_cost", target=all_enemy_hand, amount=3)))
    yield card("unit_frontier_force", ('"SpawnCardInHandBySide"', 'Name("card_unit_garrison")'),
               trigger("deploy", effect("create", card="card_unit_garrison", side="friendly", zone="hand")))
    yield card("unit_green_howards", ("OnOtherCardBecomingVeteran", "IsLocatedOnBoard", '"DrawCardsFromDeckBySide"'),
               trigger("other_becoming_veteran", draw(1), active_in="board"))
    yield card("unit_1st_gurkha_rifles", ("IsOrder", "IsLocatedOnBoard", "EqualEqual_ByteByte", '"ChangeAttack"'),
               trigger("other_played_from_hand", when(subject_is(query("friendly", "any", kind="order")),
                                                     effect("native_stat", target=SOURCE, stat="attack", amount=1)),
                       active_in="board"))
    yield card("unit_185th_brigade", ("OnCardDealDamage_ModifyDamageDealt", "IsLocation", "v_fromAttack"),
               combat={"damage_bonus": [{"kinds": ["hq"], "amount": 3}]})
    yield card("unit_2_pounder", ("OnCardDealDamage_ModifyDamageDealt", "IsTank", "Add_IntInt"),
               combat={"damage_bonus": [{"kinds": ["tank"], "amount": 1}]})
    yield card("unit_6_pounder", ("OnCardDealDamage_ModifyDamageDealt", "IsTank", "Multiply_IntInt"),
               combat={"tank_factor": 2})
    yield card("unit_comet1", ("OnCardDealDamage", "IsLocation", "GetOppositeSide", '"DrawCardsFromDeckBySide"'),
               trigger("damage", when(subject_is(query("enemy", "board", kind="hq")), draw(1))))

    taxed_cards = query("friendly", "hand", not_faction="Britain")
    all_taxed = target("all", taxed_cards)
    tax_new_card = when(subject_is(taxed_cards), *replace_cost(SUBJECT, 2))
    targeted_by_enemy = condition("and", conditions=[
        subject_is(query("enemy", "any")),
        condition("exists", target=CHOSEN),
        equals(number("card_id", target=CHOSEN), number("card_id", target=SOURCE)),
    ])
    yield card("unit_raf_mustang",
               ("OnBeforeOtherCardAttacks", "OnBeforeOtherCardPlayedFromHand", "OnEnterPlay",
                "OnLeaveBoardOrOwner", "OnOtherCardDrawnFromDeck", "OnOtherCardReset",
                "OnOtherCardSpawnedInHand", '"ChangeKreditCost"', '"DrawCardsFromDeckBySide"'),
               trigger("enter_play", *replace_cost(all_taxed, 2), active_in="board"),
               trigger("leave_board", clear_cost(all_taxed)),
               trigger("other_drawn", tax_new_card, active_in="board"),
               trigger("other_spawn_hand", tax_new_card, active_in="board"),
               trigger("other_reset", tax_new_card, active_in="board"),
               trigger("before_other_played_from_hand", when(targeted_by_enemy, draw(1)), active_in="board"),
               trigger("before_defend", draw(1), active_in="board"))

    def create_order(id):
        return effect("create", card="card_event_" + id, side="friendly", zone="hand")

    for id, first, second in (
        ("royal_research", "radar", "expanded_royal_research"),
        ("expanded_royal_research", "synthetic_rubber", "advanced_royal_research"),
        ("advanced_royal_research", "active_sonar", "bletchley_park"),
    ):
        mark_seen = [effect("mark_hand_seen", target={"kind": "created"})] if id != "advanced_royal_research" else []
        yield card("event_" + id, ("WhichChooseOne", '"SpawnCardInHandBySide"',
                   f'Name("card_event_{first}")', f'Name("card_event_{second}")'),
                   trigger("deploy", when(equals(number("choose_one"), 0), create_order(first), *mark_seen,
                                          otherwise=[create_order(second), *mark_seen])),
                   choose_one_count=2)

    attack_to_defense = effect("set_stat", target=CHOSEN, stat="attack", keep_attack_buffs=True,
                               value=number("defense", target=CHOSEN))
    yield card("event_synthetic_rubber",
               ("IsUnit", "getAndDecryptAttack", "getTotalDefense", '"ChangeDefense"', '"ChangeAttack"'),
               trigger("deploy", buff_defense(CHOSEN, 4), attack_to_defense), targeting=unit)
    yield card("event_naval_support",
               ("IsUnit", "getAndDecryptAttack", "getTotalDefense", '"ChangeAttack"'),
               trigger("deploy", attack_to_defense), targeting=unit)
    yield card("unit_coldstream_guards", ('"SpawnCardInHandBySide"', 'Name("card_event_naval_support")'),
               trigger("deploy", create_order("naval_support")))
    yield card("event_bletchley_park",
               ('"GetCardsInHandBySide"', "getTotalKreditCost", '"MoveMultipleCardsToTopOfOwnersDeck"',
                '"GetCardsOnBoardBySide"', "getAndDecryptKredit", '"MoveCardToTopOfOwnersDeck"'),
               trigger("deploy",
                       effect("hand_to_deck", target=target("all", query(
                           "enemy", "hand", max_total_cost=5, forecast_omen=False))),
                       effect("move_card", target=target("all", query(
                           "enemy", "board", units_only=True, unrevealed_covert=False,
                           min_defense_expr=1, max_cost=5)), zone="deck", reset=True, top=True)))

    created = {"kind": "created"}
    def doubled_stat(stat):
        doubled = number("multiply", left=number(stat, target=SOURCE), right=2)
        return number("if_less", left=doubled, right=99, yes=doubled, no=99)

    def adjust_copy(stat):
        return number("subtract", left=memory(f"meteor_{stat}"), right=number(stat, target=created))

    meteor_return = [
        remember("meteor_attack", doubled_stat("attack")),
        remember("meteor_defense", doubled_stat("defense")),
        effect("remove", target=SOURCE),
        effect("create_in_deck", card="card_unit_meteor", side="friendly", count=1, random_position=True),
        effect("modify", target=created, attack=adjust_copy("attack"), defense=adjust_copy("defense")),
        remember("meteor_attack", None),
        remember("meteor_defense", None),
    ]
    yield card("unit_meteor",
               ("OnAfterAttack", "OnAttackStopped", "IsLocatedOnBoard", "getTotalAttack", "getTotalDefense",
                '"RemoveCardFromBoard"', '"SpawnCardInDeckBySide"', 'Name("card_unit_meteor")', "Multiply_IntInt",
                '"ChangeAttack"', '"ChangeDefense"'),
               trigger("after_attack", *meteor_return, active_in="board"),
               trigger("attack_stopped", *meteor_return, active_in="board"))
    yield card("unit_henschel_he_129",
               ("IsSameSideUnit", '"MakeCardsFight"', "OnCardDealDamage_ModifyDamageDealt",
                "IsGroundUnit", "IsLocation", "v_fromAttack", "v_fromFight"),
               trigger("deploy", effect("fight", target=CHOSEN)),
               targeting=query("enemy", "board", units_only=True), targeting_optional=True,
               combat={"damage_bonus": [{
                   "kinds": ["infantry", "tank", "artillery", "hq"], "amount": 2, "attack_or_fight_only": True,
               }]})

    targetable_units = query("any", "board", units_only=True, unrevealed_covert=False)
    attack_below_chosen = number("subtract", left=number("attack", target=CHOSEN), right=1)
    weaker = number("count", query={**targetable_units, "max_attack_expr": attack_below_chosen})
    unique_strongest = condition("and", conditions=[
        condition("matches", target=CHOSEN, query=targetable_units),
        equals(number("count", query=targetable_units), number("add", left=weaker, right=1)),
    ])
    yield card("event_dagger_has_struck", ('"PinUnit"', '"DestroyCard"', '"GetAllUnitsOnBoard"', "GreaterEqual_IntInt"),
               trigger("deploy", effect("pin", target=CHOSEN),
                       when(unique_strongest, effect("destroy", target=CHOSEN))), targeting=targetable_units)
    yield card("unit_yak_7", ("IsSideActive", "IsLocatedOnBoard", '"DrawCardsFromDeckBySide"', '"DamageCard"'),
               trigger("start_turn", draw(1), effect("damage", target=own_hq, amount=1),
                       active_in="board", turn_side="friendly"))
    bound = {"kind": "bound"}
    yield card("event_punish", ('"GetRandomCard"', '"DiscardCardFromHand"', '"cardSeen"', '"DrawCardsFromDeckBySide"'),
               trigger("deploy", effect("bind", target=target("random", query("enemy", "hand")), effects=[
                   effect("discard_cards", target=bound),
                   when(condition("matches", target=bound, query=query("enemy", "discard", card_seen=True)), draw(1)),
               ])))
    yield card("unit_lublin_r_xiii", ('"AddIntelToCard"', '"RevealCard"', '"hasCovert"'),
               trigger("deploy", effect("reveal", target=CHOSEN)),
               targeting=query("any", "board", units_only=True, covert_only=True), targeting_optional=True,
               combat={"grants_friendly_intel": True})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("bpir", type=Path)
    parser.add_argument("assets", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    assets = {p.stem: p for p in args.assets.rglob("*.uasset")}
    metadata = json.loads((ROOT / "local-data/training_cards.json").read_text(encoding="utf-8"))
    codes = json.loads((ROOT / "local-data/deckCodeIDsTable2.json").read_text(encoding="utf-8-sig"))
    cards = list(lower(args.bpir, assets, {d["id"]: d for d in metadata},
                       {d["card"]: d["deck_code_id"] for d in codes}))
    pack = dict(id="training-blueprints", version=1, cards=cards)
    args.output.write_text(json.dumps(pack, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
