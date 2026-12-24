import argparse
from importlib.metadata import version


def main() -> int:
    parser = argparse.ArgumentParser(prog="agent-smoke")
    parser.add_argument("--version", action="version", version=version("agent-dev-cli"))
    parser.parse_args()
    parser.print_help()
    return 0
