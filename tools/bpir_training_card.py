import argparse
import hashlib
import json
import subprocess
from pathlib import Path

# Review each new asset revision before extending this narrow lowering rule.
MI5_PACKAGE = {
    ".uasset": "f3c58990db6b43d41e7b0dfa2b6656d102b5b3d1fe0ae8823cdcc16ed71d6df4",
    ".uexp": "79d02d60667871faf655061b1302ff205021d206019f42cdcdeec32e9295c9c0",
}

def convert_mi5(bpir: Path, asset: Path) -> dict:
    for suffix, expected in MI5_PACKAGE.items():
        file = asset.with_suffix(suffix)
        if hashlib.sha256(file.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Unreviewed MI5 asset revision: {file}")
    subprocess.run([bpir, "check", asset], check=True)
    cpp = subprocess.run([bpir, "cpp", asset], check=True, capture_output=True, text=True).stdout
    steps = [
        "BaseCardObject.IsLocatedInHand",
        "KismetMathLibrary.NotEqual_ByteByte",
        '"GetRandomCard"',
        '"MoveCardToTopOfOwnersDeck"',
        '"DrawCardsFromDeckBySide"',
    ]
    if not all(step in cpp for step in steps) or sorted(steps, key=cpp.index) != steps:
        raise ValueError("BPIR2Cpp output does not match the reviewed MI5 lowering")
    return {
        "id": "card_event_mi_5",
        "title": "MI5",
        "kind": "order",
        "faction": "Britain",
        "cost": 3,
        "operation_cost": 0,
        "attack": 0,
        "defense": 0,
        "blitz": False,
        "native_code": "0l",
        "effects": [{
            "on": "deploy",
            "effects": [
                {
                    "op": "move_card",
                    "target": {"kind": "random", "query": {"side": "enemy", "area": "hand"}},
                    "zone": "deck",
                    "reset": True,
                    "top": True,
                },
                {"op": "draw", "side": "friendly", "count": 1},
            ],
        }],
    }

def main() -> None:
    parser = argparse.ArgumentParser(description="Lower the reviewed MI5 Blueprint into Headless card IR")
    parser.add_argument("bpir", type=Path)
    parser.add_argument("asset", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    definition = convert_mi5(args.bpir, args.asset)
    args.output.write_text(json.dumps(definition, indent=2) + "\n", encoding="utf-8")

if __name__ == "__main__":
    main()
