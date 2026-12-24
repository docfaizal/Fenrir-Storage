import argparse
import subprocess
import sys
import tarfile
from importlib.metadata import version
from pathlib import Path

from .archive import Failure, relpath
from .device import Device, run
from .push import push
from .transfer import backup, lock, restore, show_backup


def parser():
    parser = argparse.ArgumentParser(prog="fenrir-storage", description="Selective Android shared-storage migration.")
    parser.add_argument("--version", action="version", version=version("fenrir-storage"))
    actions = parser.add_subparsers(dest="action")
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--adb", default="adb", help="ADB executable on PATH or absolute path")
    common.add_argument("--serial", help="ADB serial from adb devices, including a wireless IP:port")
    actions.add_parser("doctor", parents=[common], help="Check the host ADB executable")
    actions.add_parser("gui", parents=[common], help="Open the Windows transfer workspace")
    listing = actions.add_parser("list", parents=[common], help="List device folders")
    listing.add_argument("--root", action="store_true")
    listing.add_argument("--path")
    sending = actions.add_parser("push", parents=[common], help="Send selected local folders to Android")
    sending.set_defaults(root=False)
    sending.add_argument("--source", nargs="+", required=True)
    sending.add_argument("--destination", required=True, help="Existing shared-storage folder; use . for its root")
    sending.add_argument("--mode", choices=("tar", "direct"), default="tar")
    sending.add_argument("--as-shell", action="store_true", help="Drop rooted KernelSU ADB to UID 2000 for TAR")
    sending.add_argument("--dry-run", action="store_true")
    sending.add_argument("--overwrite", action="store_true")
    sending.add_argument("--verify-restored", action="store_true", help="Verify published file hashes before stamping")
    for action in ("backup", "restore", "verify", "catalog"):
        online = action in ("backup", "restore")
        command = actions.add_parser(action, parents=[common] if online else [])
        command.add_argument("--output", required=True, help="Local backup set directory")
        command.add_argument("--select", nargs="+", required=action == "backup", help="Exact relative folder paths")
        if online:
            command.add_argument("--mode", choices=["tar", "direct", "hybrid"], default="tar")
            command.add_argument("--direct-select", nargs="+", help="Hybrid mode direct-transfer prefixes")
            command.add_argument("--resume", action="store_true", help="Reuse completed work after interruption")
        if action == "backup":
            command.add_argument("--root", action="store_true", help="Read primary shared storage via su")
            command.add_argument("--verify-source", action="store_true", help="Compare SHA-256 on the source device")
            command.add_argument("--media-store", action="store_true", help="Record accessible MediaStore dates separately")
        if action == "restore":
            command.set_defaults(root=False)
            command.add_argument("--as-shell", action="store_true",
                                 help="With a rooted KernelSU daemon, drop to UID 2000 for TAR restore")
            command.add_argument("--destination", help="Existing shared-storage subfolder to restore under")
            command.add_argument("--dry-run", action="store_true", help="Verify the archives and show the restore plan")
            command.add_argument("--overwrite", action="store_true", help="Explicitly permit replacing matching files")
            command.add_argument("--verify-restored", action="store_true", help="Hash published files again on the device")
    return parser


def execute(args):
    if args.action == "doctor":
        print(run([args.adb, "version"]).decode().strip())
    elif args.action == "gui":
        from .gui import launch
        launch(args.adb, args.serial)
    elif args.action == "list":
        Device(args).list_dirs(relpath(args.path) if args.path else None, args.root)
    elif args.action == "backup":
        backup(args, Device(args))
    elif args.action in ("restore", "push"):
        if args.as_shell and args.mode != "tar":
            raise Failure("--as-shell requires --mode tar.")
        operation = restore if args.action == "restore" else push
        operation(args, Device(args))
    else:
        folder = Path(args.output)
        if not folder.is_dir():
            raise Failure("Backup directory does not exist.")
        with lock(folder):
            show_backup(args)


def main(argv=None) -> int:
    cli = parser()
    args = cli.parse_args(argv)
    try:
        if args.action is None:
            cli.print_help()
        else:
            execute(args)
        return 0
    except KeyboardInterrupt:
        print("\nInterrupted. Earlier published files may remain; keep the backup.", file=sys.stderr)
        return 130
    except (Failure, OSError, tarfile.TarError, ValueError, KeyError, TypeError, subprocess.TimeoutExpired) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1
