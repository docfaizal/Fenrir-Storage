#!/usr/bin/env python3
"""Transport fixture. Shell utilities act only on directories made by the tests."""

import os
import shlex
import shutil
import sys
from pathlib import Path

args = sys.argv[1:]
if args[:1] == ["-s"]:
    assert args[1] == "127.0.0.1:5555"
    args = args[2:]
match args:
    case ["get-serialno"]:
        print("127.0.0.1:5555")
    case ["features"]:
        print("shell_v2,stat_v2")
    case ["shell", "-T", command]:
        root = command.startswith("su -c ")
        if root:
            command = shlex.split(command)[2]
        if command == "id -u":
            print("0" if root else "2000")
        elif command.startswith("content query "):
            print("Row: 0 _id=1, datetaken=1730000000000, date_modified=1730000000, date_added=1730000123")
        elif command.startswith("tar ") and os.getenv("FENRIR_FAKE_TAR_EXIT"):
            sys.exit(17)
        else:
            os.execvp("sh", ["sh", "-c", command])
    case ["pull", "-a", "-Z", source, target]:
        shutil.copytree(source, target, copy_function=shutil.copy2)
    case ["push", "-Z", source, target]:
        shutil.copytree(source, Path(target) / Path(source).name, copy_function=shutil.copy2)
    case _:
        sys.exit("Unexpected fake ADB command")
