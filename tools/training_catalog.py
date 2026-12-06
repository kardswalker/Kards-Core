"""Build the training catalog from Flora's card JSON exports for the static order."""
import argparse
import json
from functools import cache
from pathlib import Path

def read(path):
    return json.loads(path.read_text(encoding="utf-8-sig"))

def enum(value):
    return value.rsplit("::", 1)[-1] if isinstance(value, str) else ""

def display(value):
    if isinstance(value, str):
        return value
    return next((value[k] for k in ("SourceString", "CultureInvariantString", "LocalizedString") if k in value), "") if isinstance(value, dict) else ""

def asset_path(value):
    if isinstance(value, dict):
        return value.get("AssetPathName") or value.get("ObjectPath") or ""
    return value

def flatten(value):
    if isinstance(value, dict):
        if "AssetPathName" in value:
            return value["AssetPathName"]
        return {k: flatten(v) for k, v in value.items()}
    return [flatten(v) for v in value] if isinstance(value, list) else value

def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("cards_dir", type=Path, help="Flora export directory containing kards/Content")
    cli.add_argument("registry", type=Path, help="Registry card entries with PrimaryAssetName tags")
    cli.add_argument("order", type=Path)
    cli.add_argument("out", type=Path)
    args = cli.parse_args()

    @cache
    def properties(package):
        path = args.cards_dir / "kards/Content" / (package.removeprefix("/Game/") + ".json")
        exports = read(path)
        generated = next(e for e in exports if e["Type"] == "BlueprintGeneratedClass")
        parent = generated.get("SuperStruct", {}).get("ObjectPath", "")
        inherited = {}
        if parent.startswith("kards/Content/"):
            parent = "/Game/" + parent.removeprefix("kards/Content/").rsplit(".", 1)[0]
            inherited = properties(parent)
        cdo = next(e for e in exports if e["Name"] == "Default__" + generated["Name"])
        return inherited | cdo.get("Properties", {})

    packages = {
        r["tags"]["PrimaryAssetName"]: r["package"]
        for r in read(args.registry)
        if r["type"] == "Blueprint" and r["tags"].get("PrimaryAssetType") == "BaseCardObject"
    }
    result = []
    order = read(args.order)
    for name in order:
        props = properties(packages[name])
        raw = flatten(props)
        # Normalize the serialized Unreal enum names to the names the host expects.
        triggers = [enum(t) for t in props.get("usedTriggers", [])]
        raw["usedTriggers"] = triggers
        tags = props.get("GameplayTags", [])
        tags = [t.get("TagName", "") if isinstance(t, dict) else t for t in tags]
        raw["GameplayTags"] = tags
        raw["extraHelpBubbleTypes"] = [enum(t) for t in props.get("extraHelpTextBubbleTypes", [])]
        choices = props.get("chooseOneCards", [])
        raw["chooseOneCards"] = choices
        for search, target in (("name", "name"), ("type", "type"), ("text", "text")):
            key = next((k for k in raw if k.casefold() == search), None)
            if key and key != target:
                raw[target] = raw.pop(key)
        kind = enum(props.get("Type", props.get("type")))
        if name.startswith("card_location_"):
            kind = "location"
        elif not kind:
            kind = "order"
        if kind == "location":
            raw.setdefault("defense", 20)
        # Presentation properties do not participate in rules. Preserve asset paths that
        # identify weather cards and all card defaults used by the VM.
        keep = {k: v for k, v in raw.items() if k not in {
            "UberGraphFrame", "Image", "flavorText", "artist", "historyPhoto",
            "historyPhotoSource", "historyPhotoIdentificationCode", "historyPhotoAuthor",
            "historyPhotoDescription", "historyTypeDescription", "historyPhotoSize",
        }}
        data = dict(
            id=name, name=display(props.get("title")) or name,
            type=kind, faction=enum(props.get("faction")), cardSet=enum(props.get("cardSet")),
            rarity=enum(props.get("rarity")), text=display(props.get("Text")),
            flags={k: v for k, v in props.items() if k.lower().startswith("has") and isinstance(v, bool)},
            usedTriggers=triggers, gameplayTags=tags,
            spawnCardName=props.get("spawnCardName", ""),
            chooseOneCards=[x for x in choices if isinstance(x, str)],
            raw=keep,
        )
        result.append(data)
    args.out.write_text(json.dumps(result, separators=(",", ":"), ensure_ascii=False) + "\n", encoding="utf-8")

if __name__ == "__main__":
    main()
