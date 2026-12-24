import argparse
from importlib.metadata import version


def main() -> int:
    parser = argparse.ArgumentParser(prog="fenrir-storage")
    parser.add_argument("--version", action="version", version=version("fenrir-storage"))
    parser.parse_args()
    parser.print_help()
    return 0
