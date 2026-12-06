"""Copy the runtime data from an existing fyserver-Axum checkout into local-data."""

import argparse
from pathlib import Path
from shutil import copyfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="fyserver-Axum checkout")
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parents[1] / "local-data")
    args = parser.parse_args()

    required = (
        "library/deckCodeIDsTable2.json",
        "kards_core/data/training_cards.json",
        "kards_core/data/training.kir",
        "kards_core/data/classvars.json",
        "kards_core/data/client_static_order.json",
        "kards_core/data/client_static_order_runtime.json",
    )
    missing = [file for file in required if not (args.source / file).is_file()]
    if missing:
        parser.error("missing files under the source checkout: " + ", ".join(missing))

    args.output.mkdir(parents=True, exist_ok=True)
    optional = args.source / "tools/research/campaign-decks.json"
    files = [args.source / file for file in required]
    if optional.is_file():
        files.append(optional)
    for source in files:
        destination = args.output / source.name
        if source.resolve() != destination.resolve():
            copyfile(source, destination)
        print(destination)


if __name__ == "__main__":
    main()
