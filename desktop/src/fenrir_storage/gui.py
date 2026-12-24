"""Local Windows workspace for selecting folders and running Fenrir transfers."""

import os
import queue
import threading
import tkinter as tk
from contextlib import suppress
from pathlib import Path
from tkinter import filedialog, messagebox, ttk
from types import SimpleNamespace

from . import execute, parser
from .archive import Failure, inspect_archive, selections
from .device import Device, run
from .jobs import Job, check_cancelled
from .transfer import catalog, lock


_SURFACE = "#ffffff"
_BACKGROUND = "#eef2f6"
_INK = "#17283d"
_MUTED = "#456078"
_NAVY = "#152b44"
_ACCENT = "#155e63"
_BORDER = "#cbd6df"


def _devices(adb):
    ready = {}
    waiting = 0
    raw = run([adb, "devices", "-l"]).decode("utf-8", "replace")
    for line in raw.splitlines():
        fields = line.split()
        if len(fields) < 2 or line.startswith("List of"):
            continue
        serial, state, *details = fields
        if state != "device":
            waiting += 1
            continue
        model = next((value[6:].replace("_", " ") for value in details if value.startswith("model:")), "Android")
        connection = "Wireless" if ":" in serial or "_tcp" in serial else "ADB"
        ready[f"{model} · {connection} · {serial}"] = serial
    return ready, waiting


def _windows_folders(path):
    folders = []
    with os.scandir(path) as items:
        for item in items:
            check_cancelled()
            if item.is_dir(follow_symlinks=False):
                folders.append(Path(item.path))
                if len(folders) > 5000:
                    raise Failure("This folder has more than 5,000 subfolders. Open a more specific location.")
    return sorted(folders, key=lambda folder: (folder.name.casefold(), folder.name))


def _archive_rows(folder):
    folder = Path(folder)
    with lock(folder):
        if not any(folder.glob("ds_*.tar.json")):
            return []
        return catalog(folder)


def _archive_dirs(folder, archive, selected):
    with lock(Path(folder)):
        return sorted(name for name, item in inspect_archive(archive, selected).items()
                      if item.directory and name != selected)


class Workspace:
    def __init__(self, window, adb, serial):
        self.window = window
        self.adb = adb
        self.requested_serial = serial
        self.devices = {}
        self.active = None
        self.closing = False
        self.completed = queue.SimpleQueue()
        self.controls = []
        self.readonly_controls = []
        self.phone_paths = {}
        self.loaded_folders = set()
        self.local_paths = {}
        self.windows_selection = {}
        self.archive_paths = {}
        self.archive_subfolders = []
        self.backup_folder = ""
        self.local_folder = None
        self.target = None
        self.device_name = tk.StringVar(window)
        self.backup_text = tk.StringVar(window, "Choose where backup archives go")
        self.target_text = tk.StringVar(window, "Choose a phone destination")
        self.windows_path = tk.StringVar(window, "Browse to a Windows folder")
        self.queue_text = tk.StringVar(window, "Selected for Push")
        self.restore_text = tk.StringVar(window, "Select archives or choose folders inside one archive")
        self.status = tk.StringVar(window, "Looking for connected devices…")
        self.mode = tk.StringVar(window, "tar")
        self.verify_hashes = tk.BooleanVar(window, True)
        self.resume = tk.BooleanVar(window, False)
        self.root_read = tk.BooleanVar(window, False)
        self.shell_uid = tk.BooleanVar(window, False)
        self.overwrite = tk.BooleanVar(window, False)
        self.parser = parser()
        self.build()
        self.window.protocol("WM_DELETE_WINDOW", self.close)
        self.window.after_idle(self.refresh_devices)

    def configure_styles(self):
        style = ttk.Style(self.window)
        style.theme_use("clam")
        style.configure(".", font=("Segoe UI", 10), foreground=_INK, background=_BACKGROUND)
        style.configure("Surface.TFrame", background=_SURFACE)
        style.configure("Surface.TLabel", background=_SURFACE)
        style.configure("Section.TLabel", font=("Segoe UI", 12, "bold"), background=_SURFACE)
        style.configure("Muted.TLabel", foreground=_MUTED, background=_SURFACE)
        style.configure("TButton", padding=(12, 6))
        style.configure("Primary.TButton", background=_ACCENT, foreground=_SURFACE, padding=(17, 7))
        style.map("Primary.TButton", background=[("disabled", _BORDER), ("active", "#114b50")],
                  foreground=[("disabled", _MUTED)])
        style.configure("Treeview", rowheight=27, background=_SURFACE, fieldbackground=_SURFACE, borderwidth=1)
        style.map("Treeview", background=[("selected", "#d4eae8")], foreground=[("selected", _INK)])
        style.configure("Treeview.Heading", background="#e5edf3", font=("Segoe UI", 9, "bold"))
        style.configure("TNotebook", background=_SURFACE, borderwidth=0, tabmargins=0)
        style.configure("TNotebook.Tab", padding=(13, 6))
        style.map("TNotebook.Tab", background=[("selected", "#dcece9")])
        style.configure("Horizontal.TProgressbar", background=_ACCENT, troughcolor="#dce5ec")

    def build(self):
        self.window.title("Fenrir Storage")
        self.window.geometry("1130x810")
        self.window.minsize(870, 690)
        self.window.configure(background=_BACKGROUND)
        self.configure_styles()

        header = tk.Frame(self.window, background=_NAVY, padx=22, pady=12)
        header.pack(fill="x")
        tk.Label(header, text="Fenrir Storage", foreground=_SURFACE, background=_NAVY,
                 font=("Segoe UI", 19, "bold")).pack(side="left")
        tk.Label(header, text="Windows transfer workspace", foreground="#c4d7e7", background=_NAVY,
                 font=("Segoe UI", 10)).pack(side="left", padx=(15, 0), pady=(6, 0))

        body = ttk.Frame(self.window, padding=(16, 12))
        body.pack(fill="both", expand=True)
        body.columnconfigure(0, weight=1)
        body.rowconfigure(1, weight=1)
        device_bar = ttk.Frame(body)
        device_bar.grid(row=0, column=0, sticky="ew", pady=(0, 10))
        ttk.Label(device_bar, text="Android device").pack(side="left", padx=(0, 10))
        self.device_picker = ttk.Combobox(device_bar, textvariable=self.device_name, state="readonly", width=53)
        self.device_picker.pack(side="left", fill="x", expand=True)
        self.readonly_controls.append(self.device_picker)
        self.device_picker.bind("<<ComboboxSelected>>", lambda _: self.select_device())
        self.button(device_bar, "Refresh devices", self.refresh_devices).pack(side="left", padx=(8, 0))

        panes = ttk.PanedWindow(body, orient="horizontal")
        panes.grid(row=1, column=0, sticky="nsew")
        phone = ttk.Frame(panes, style="Surface.TFrame", padding=12)
        windows = ttk.Frame(panes, style="Surface.TFrame", padding=12)
        panes.add(phone, weight=1)
        panes.add(windows, weight=1)
        self.build_phone(phone)
        self.build_windows(windows)
        actions = ttk.Frame(body)
        actions.grid(row=2, column=0, sticky="ew")
        self.build_actions(actions)

        footer = ttk.Frame(body)
        footer.grid(row=3, column=0, sticky="ew", pady=(10, 0))
        ttk.Label(footer, textvariable=self.status, anchor="w").pack(fill="x")
        self.progress = ttk.Progressbar(footer, maximum=100, length=120)
        self.progress.pack(fill="x", pady=(3, 0))
        log_frame = ttk.Frame(footer)
        log_frame.pack(fill="x", pady=(7, 0))
        self.log = tk.Text(log_frame, height=3, wrap="word", foreground=_MUTED, background=_SURFACE,
                           font=("Consolas", 9), state="disabled", relief="flat", padx=7, pady=4)
        scrollbar = ttk.Scrollbar(log_frame, orient="vertical", command=self.log.yview)
        self.log.configure(yscrollcommand=scrollbar.set)
        self.log.pack(side="left", fill="x", expand=True)
        scrollbar.pack(side="right", fill="y")

    def button(self, parent, label, action, *, primary=False):
        button = ttk.Button(parent, text=label, command=action, style="Primary.TButton" if primary else "TButton")
        self.controls.append(button)
        return button

    def tree(self, parent, **options):
        frame = ttk.Frame(parent, style="Surface.TFrame")
        frame.pack(fill="both", expand=True, pady=(6, 0))
        tree = ttk.Treeview(frame, selectmode="extended", **options)
        bar = ttk.Scrollbar(frame, orient="vertical", command=tree.yview)
        tree.configure(yscrollcommand=bar.set)
        tree.pack(side="left", fill="both", expand=True)
        bar.pack(side="right", fill="y")
        return tree

    def build_phone(self, panel):
        line = ttk.Frame(panel, style="Surface.TFrame")
        line.pack(fill="x")
        ttk.Label(line, text="Android folders", style="Section.TLabel").pack(side="left")
        self.button(line, "Reload", self.load_phone_root).pack(side="right")
        ttk.Label(panel, text="Use Ctrl or Shift to select folders for Backup.", style="Muted.TLabel").pack(anchor="w")
        self.phone_tree = self.tree(panel, show="tree headings", height=9)
        self.phone_tree.heading("#0", text="Folder")
        self.phone_tree.column("#0", stretch=True, minwidth=160)
        self.phone_tree.bind("<<TreeviewOpen>>", self.open_phone_folder)

        target = ttk.Frame(panel, style="Surface.TFrame")
        target.pack(fill="x", pady=(8, 0))
        self.button(target, "Set destination", self.choose_target).pack(side="left", padx=(0, 8))
        ttk.Label(target, textvariable=self.target_text, wraplength=245, style="Muted.TLabel").pack(side="left")

    def build_windows(self, panel):
        ttk.Label(panel, text="Windows folders and archives", style="Section.TLabel").pack(anchor="w")
        tabs = ttk.Notebook(panel)
        tabs.pack(fill="both", expand=True, pady=(7, 0))
        files = ttk.Frame(tabs, padding=7, style="Surface.TFrame")
        archives = ttk.Frame(tabs, padding=7, style="Surface.TFrame")
        tabs.add(files, text="Folders to push")
        tabs.add(archives, text="Backup archives")
        self.build_local_browser(files)
        self.build_catalog(archives)

    def build_local_browser(self, panel):
        bar = ttk.Frame(panel, style="Surface.TFrame")
        bar.pack(fill="x")
        self.button(bar, "Browse…", self.browse_windows).pack(side="left")
        self.button(bar, "Up", self.up_windows).pack(side="left", padx=(6, 0))
        self.button(bar, "Add current", lambda: self.add_sources(current=True)).pack(side="right")
        ttk.Label(panel, textvariable=self.windows_path, wraplength=390,
                  style="Muted.TLabel").pack(fill="x", pady=(3, 0))
        self.local_tree = self.tree(panel, show="tree headings", height=4)
        self.local_tree.heading("#0", text="Windows subfolders")
        self.local_tree.column("#0", stretch=True, minwidth=150)
        self.local_tree.bind("<Double-1>", self.open_windows_folder)
        queue_bar = ttk.Frame(panel, style="Surface.TFrame")
        queue_bar.pack(fill="x", pady=(6, 0))
        ttk.Label(queue_bar, textvariable=self.queue_text, style="Surface.TLabel").pack(side="left")
        self.button(queue_bar, "Add selected", self.add_sources).pack(side="right")
        self.button(queue_bar, "Remove", self.remove_sources).pack(side="right", padx=(0, 6))
        self.source_tree = self.tree(panel, show="tree", height=3)
        self.source_tree.column("#0", stretch=True, minwidth=150)

    def build_catalog(self, panel):
        bar = ttk.Frame(panel, style="Surface.TFrame")
        bar.pack(fill="x")
        self.button(bar, "Reload", self.refresh_catalog).pack(side="left")
        self.button(bar, "Choose subfolders…", self.choose_archive_folders).pack(side="left", padx=(6, 0))
        self.button(bar, "Verify", self.verify_catalog).pack(side="right")
        self.archive_tree = self.tree(panel, columns=("files", "mode"), show="tree headings", height=8)
        for key, label, width in (("#0", "Archived folder", 240), ("files", "Files", 64), ("mode", "Mode", 65)):
            self.archive_tree.heading(key, text=label)
            self.archive_tree.column(key, width=width, stretch=key == "#0")
        self.archive_tree.bind("<<TreeviewSelect>>", lambda _: self.reset_archive_selection())
        ttk.Label(panel, textvariable=self.restore_text, style="Muted.TLabel", wraplength=390).pack(
            anchor="w", pady=(6, 0))

    def build_actions(self, parent):
        bar = ttk.Frame(parent)
        bar.pack(fill="x", pady=(9, 0))
        self.button(bar, "Backup folder…", self.browse_backup).pack(side="left")
        ttk.Label(bar, textvariable=self.backup_text, wraplength=500).pack(side="left", padx=(8, 0))
        settings = ttk.Frame(parent)
        settings.pack(fill="x", pady=(6, 0))
        access = ttk.Frame(parent)
        access.pack(fill="x", pady=(3, 0))
        ttk.Label(settings, text="Mode").pack(side="left")
        modes = ttk.Combobox(settings, values=("tar", "direct", "hybrid"), state="readonly",
                             textvariable=self.mode, width=8)
        modes.pack(side="left", padx=(6, 10))
        self.readonly_controls.append(modes)
        for row, label, variable, action in (
            (settings, "SHA-256 read-back", self.verify_hashes, None),
            (settings, "Resume backup or restore", self.resume, None),
            (access, "Root for backup", self.root_read, self.load_phone_root),
            (access, "Use shell UID for writes", self.shell_uid, None),
            (access, "Replace matching files", self.overwrite, None),
        ):
            check = ttk.Checkbutton(row, text=label, variable=variable, command=action)
            check.pack(side="left", padx=(0, 10))
            self.controls.append(check)
        buttons = ttk.Frame(parent)
        buttons.pack(fill="x", pady=(7, 0))
        for label in ("Backup", "Push", "Restore"):
            self.button(buttons, label, lambda kind=label.lower(): self.transfer(kind),
                        primary=label != "Restore").pack(side="left", padx=(0, 8))
        self.cancel_button = ttk.Button(buttons, text="Cancel job", command=self.cancel, state="disabled")
        self.cancel_button.pack(side="right")

    def start(self, title, work, on_success=None):
        if self.active:
            return
        self.set_busy(True)
        self.status.set(title)
        self.append_log(title)
        self.progress.configure(mode="indeterminate")
        self.progress.start(16)
        events = queue.Queue(maxsize=160)

        def notify(kind, value):
            with suppress(queue.Full):
                events.put_nowait((kind, value))

        job = Job(notify)
        self.active = job

        def worker():
            try:
                result = job.run(work)
            except KeyboardInterrupt:
                self.completed.put(("cancelled", None))
            except Exception as error:
                self.completed.put(("failed", str(error) or type(error).__name__))
            else:
                self.completed.put(("done", result))

        threading.Thread(target=worker, name="Fenrir transfer worker").start()
        self.window.after(45, lambda: self.poll_job(events, on_success))

    def poll_job(self, events, on_success):
        for _ in range(160):
            try:
                kind, value = events.get_nowait()
            except queue.Empty:
                break
            if kind == "progress":
                message, fraction = value
                if not self.active.cancelled.is_set():
                    self.status.set(message)
                if fraction is not None:
                    self.progress.stop()
                    self.progress.configure(mode="determinate", value=max(0, min(100, fraction * 100)))
            else:
                self.append_log(value)
        try:
            outcome, result = self.completed.get_nowait()
        except queue.Empty:
            self.window.after(65, lambda: self.poll_job(events, on_success))
            return
        self.progress.stop()
        self.progress.configure(mode="determinate", value=100 if outcome == "done" else 0)
        self.active = None
        self.set_busy(False)
        if self.closing:
            self.window.destroy()
        elif outcome == "cancelled":
            self.status.set("Job cancelled. Review any files already transferred.")
            self.append_log(self.status.get())
        elif outcome == "failed":
            self.status.set("Job failed. Details are in the activity log.")
            self.append_log(result)
            messagebox.showerror("Fenrir Storage", result, parent=self.window)
        else:
            self.status.set("Complete")
            if on_success:
                on_success(result)

    def set_busy(self, busy):
        for control in self.controls:
            control.configure(state="disabled" if busy else "normal")
        for control in self.readonly_controls:
            control.configure(state="disabled" if busy else "readonly")
        self.cancel_button.configure(state="normal" if busy else "disabled")

    def append_log(self, message):
        if not message:
            return
        self.log.configure(state="normal")
        self.log.insert("end", str(message).strip() + "\n")
        if int(self.log.index("end-1c").split(".")[0]) > 200:
            self.log.delete("1.0", "61.0")
        self.log.see("end")
        self.log.configure(state="disabled")

    def cancel(self):
        if self.active:
            self.status.set("Cancelling…")
            self.cancel_button.configure(state="disabled")
            self.active.cancel()

    def close(self):
        if not self.active:
            self.window.destroy()
        elif messagebox.askyesno("Close Fenrir Storage", "Cancel the current job and close Fenrir?", parent=self.window):
            self.closing = True
            self.cancel()

    def refresh_devices(self):
        previous = self.devices.get(self.device_name.get(), self.requested_serial)

        def ready(result):
            self.devices, waiting = result
            self.device_picker.configure(values=tuple(self.devices))
            matching = next((name for name, serial in self.devices.items() if serial == previous), "")
            self.device_name.set(matching or next(iter(self.devices), ""))
            if self.devices:
                self.select_device()
            else:
                self.clear_phone()
                self.status.set("Allow USB debugging on Android, then refresh." if waiting else
                                "Connect Android over USB or ADB wireless debugging, then refresh.")

        self.start("Looking for connected devices…", lambda: _devices(self.adb), ready)

    def serial(self):
        return self.devices.get(self.device_name.get())

    def select_device(self):
        self.target = None
        self.target_text.set("Choose a phone destination")
        self.load_phone_root()

    def clear_phone(self):
        self.phone_tree.delete(*self.phone_tree.get_children())
        self.phone_paths.clear()
        self.loaded_folders.clear()

    def load_phone_root(self):
        if self.active or not self.serial():
            return
        self.clear_phone()
        node = self.insert_phone_folder("", "", "Shared storage")
        self.phone_tree.item(node, open=True)
        self.load_phone_folder(node)

    def insert_phone_folder(self, parent, path, label=None):
        node = self.phone_tree.insert(parent, "end", text=label or path.rsplit("/", 1)[-1])
        self.phone_paths[node] = path
        self.phone_tree.insert(node, "end", text="Open to list subfolders")
        return node

    def open_phone_folder(self, _):
        self.load_phone_folder(self.phone_tree.focus())

    def load_phone_folder(self, node):
        if not node or node not in self.phone_paths or node in self.loaded_folders:
            return
        if self.active:
            self.phone_tree.item(node, open=False)
            return
        prefix = self.phone_paths[node]
        serial = self.serial()
        root = self.root_read.get()
        if not serial:
            return

        def loaded(names):
            self.phone_tree.delete(*self.phone_tree.get_children(node))
            for name in names:
                self.insert_phone_folder(node, name)
            self.loaded_folders.add(node)
            self.status.set(f"{len(names):,} subfolders")

        self.start("Reading phone folders…",
                   lambda: Device(SimpleNamespace(adb=self.adb, serial=serial, root=root)).child_folders(prefix, root),
                   loaded)

    def choose_target(self):
        chosen = [self.phone_paths[node] for node in self.phone_tree.selection() if node in self.phone_paths]
        if len(chosen) != 1:
            self.hint("Select one Android folder to use as the destination.")
            return
        self.target = chosen[0]
        self.target_text.set("/" + self.target if self.target else "Shared storage root")

    def browse_windows(self):
        options = {"initialdir": str(self.local_folder)} if self.local_folder else {}
        folder = filedialog.askdirectory(parent=self.window, title="Open a Windows folder", **options)
        if folder:
            self.load_windows_folder(Path(folder))

    def up_windows(self):
        if self.local_folder and self.local_folder.parent != self.local_folder:
            self.load_windows_folder(self.local_folder.parent)

    def open_windows_folder(self, event):
        node = self.local_tree.identify_row(event.y)
        if node in self.local_paths:
            self.load_windows_folder(self.local_paths[node])

    def load_windows_folder(self, path):
        def loaded(folders):
            self.local_folder = path
            self.windows_path.set(str(path))
            self.local_tree.delete(*self.local_tree.get_children())
            self.local_paths.clear()
            for folder in folders:
                node = self.local_tree.insert("", "end", text=folder.name)
                self.local_paths[node] = folder
            self.status.set(f"{len(folders):,} Windows subfolders")

        self.start("Reading Windows folders…", lambda: _windows_folders(path), loaded)

    def add_sources(self, current=False):
        folders = ([self.local_folder] if current and self.local_folder else
                   [self.local_paths[node] for node in self.local_tree.selection() if node in self.local_paths])
        if not folders:
            self.hint("Choose Windows folders to add for Push.")
            return
        known_paths = {os.path.normcase(str(path)) for path in self.windows_selection.values()}
        for folder in folders:
            if os.path.normcase(str(folder)) in known_paths:
                continue
            node = self.source_tree.insert("", "end", text=str(folder))
            self.windows_selection[node] = folder
            known_paths.add(os.path.normcase(str(folder)))
        self.update_sources()

    def remove_sources(self):
        for node in self.source_tree.selection():
            self.windows_selection.pop(node, None)
            self.source_tree.delete(node)
        self.update_sources()

    def update_sources(self):
        self.queue_text.set(f"{len(self.windows_selection):,} selected for Push")

    def browse_backup(self):
        options = {"initialdir": self.backup_folder} if self.backup_folder else {}
        folder = filedialog.askdirectory(parent=self.window, title="Choose the local backup folder", **options)
        if folder:
            self.backup_folder = folder
            self.backup_text.set(folder)
            self.refresh_catalog()

    def refresh_catalog(self):
        folder = self.backup_folder
        if not folder:
            self.hint("Choose the local backup folder first.")
            return

        def loaded(rows):
            self.archive_tree.delete(*self.archive_tree.get_children())
            self.archive_paths.clear()
            self.reset_archive_selection()
            for manifest, archive in rows:
                node = self.archive_tree.insert("", "end", text=manifest["selected"],
                                                values=(f"{manifest['counts']['files']:,}", manifest.get("mode", "")))
                self.archive_paths[node] = manifest["selected"], archive
            self.status.set(f"{len(rows):,} backup archives")

        self.start("Reading backup archives…", lambda: _archive_rows(folder), loaded)

    def reset_archive_selection(self):
        self.archive_subfolders = []
        self.restore_text.set("Select archives or choose folders inside one archive")

    def choose_archive_folders(self):
        nodes = self.archive_tree.selection()
        if len(nodes) != 1 or nodes[0] not in self.archive_paths:
            self.hint("Select one archive to browse its subfolders.")
            return
        prefix, archive = self.archive_paths[nodes[0]]
        folder = self.backup_folder
        self.start("Reading archived folders…", lambda: _archive_dirs(folder, archive, prefix),
                   lambda paths: self.show_archive_folders(paths, prefix) if self.archive_tree.selection() == nodes
                   else None)

    def show_archive_folders(self, paths, prefix):
        if not paths:
            self.hint("The archive has no subfolders. Select the archive to restore the whole folder.")
            return
        dialog = tk.Toplevel(self.window)
        dialog.title("Choose archived subfolders")
        dialog.transient(self.window)
        dialog.geometry("590x400")
        panel = ttk.Frame(dialog, padding=12)
        panel.pack(fill="both", expand=True)
        ttk.Label(panel, text=prefix).pack(anchor="w")
        ttk.Label(panel, text="Filter folders and use Ctrl or Shift to select across the list.").pack(anchor="w")
        query = tk.StringVar(dialog)
        search = ttk.Entry(panel, textvariable=query)
        search.pack(fill="x", pady=(5, 1))
        summary = tk.StringVar(dialog)
        ttk.Label(panel, textvariable=summary).pack(anchor="w")
        tree = self.tree(panel, show="tree")
        selected = set()

        def collect():
            selected.difference_update(int(node) for node in tree.get_children())
            selected.update(int(node) for node in tree.selection())

        def filter_paths(*_):
            collect()
            tree.delete(*tree.get_children())
            text = query.get().casefold()
            visible = []
            for index, name in enumerate(paths):
                label = name[len(prefix) + 1:]
                if text in label.casefold():
                    visible.append((index, label))
                if len(visible) > 300:
                    break
            for index, label in visible[:300]:
                node = tree.insert("", "end", iid=str(index), text=label)
                if index in selected:
                    tree.selection_add(node)
            summary.set("Showing the first 300 matches" if len(visible) > 300 else f"{len(visible)} matches")

        def apply():
            collect()
            if not selected:
                messagebox.showinfo("Fenrir Storage", "Select at least one subfolder.", parent=dialog)
                return
            try:
                self.archive_subfolders = selections([paths[index] for index in sorted(selected)])
            except Failure as error:
                messagebox.showerror("Fenrir Storage", str(error), parent=dialog)
                return
            self.restore_text.set(f"{len(self.archive_subfolders):,} archived subfolders selected")
            dialog.destroy()

        ttk.Button(panel, text="Use selection", command=apply).pack(anchor="e", pady=(8, 0))
        query.trace_add("write", filter_paths)
        filter_paths()
        search.focus_set()
        dialog.bind("<Escape>", lambda _: dialog.destroy())
        dialog.grab_set()

    def archive_selection(self):
        return (self.archive_subfolders or
                [self.archive_paths[node][0] for node in self.archive_tree.selection() if node in self.archive_paths])

    def verify_catalog(self):
        if not self.backup_folder:
            self.hint("Choose the local backup folder first.")
            return
        arguments = ["verify", "--output", self.backup_folder]
        if chosen := self.archive_selection():
            arguments.extend(["--select", *["./" + path for path in chosen]])
        self.run_arguments("Verifying backup archives…", arguments)

    def transfer(self, kind):
        if self.active:
            return
        try:
            arguments, sources, destination = self.transfer_request(kind)
        except Failure as error:
            self.hint(str(error))
            return
        preview = "\n".join(sources[:8])
        if len(sources) > 8:
            preview += f"\n…and {len(sources) - 8:,} more"
        preview += f"\n\nDestination\n{destination}\n\nMode   {self.mode.get().upper()}"
        if kind != "backup" and self.shell_uid.get():
            preview += "\nUse shell UID 2000 for TAR writes"
        if self.verify_hashes.get():
            preview += "\nSHA-256 read-back enabled"
        if not messagebox.askokcancel(f"{kind.title()} preview", preview, parent=self.window):
            return
        if "--overwrite" in arguments and not messagebox.askyesno(
            "Replace files", "Replace matching destination files for this transfer?", icon="warning", parent=self.window
        ):
            return
        self.run_arguments(f"Starting {kind}…", arguments,
                           (lambda _: self.refresh_catalog()) if kind == "backup" else None)

    def transfer_request(self, kind):
        serial = self.serial()
        if not serial:
            raise Failure("Select a connected Android device first.")
        mode = self.mode.get()
        arguments = [kind, "--adb", self.adb, "--serial", serial, "--mode", mode]
        if kind in ("backup", "restore"):
            if not self.backup_folder:
                raise Failure("Choose the local backup folder first.")
            arguments.extend(["--output", self.backup_folder])
            if self.resume.get():
                arguments.append("--resume")
        if kind == "backup":
            sources = [self.phone_paths[node] for node in self.phone_tree.selection() if self.phone_paths.get(node)]
            if not sources:
                raise Failure("Select Android folders for Backup.")
            arguments.extend(["--select", *["./" + path for path in selections(sources)]])
            if self.root_read.get():
                arguments.append("--root")
            if self.verify_hashes.get():
                arguments.append("--verify-source")
            return arguments, sources, self.backup_folder

        if self.target is None:
            raise Failure("Select an Android destination folder and click Set destination.")
        if self.shell_uid.get():
            if mode != "tar":
                raise Failure("Select TAR mode when using shell UID 2000 for writes.")
            arguments.append("--as-shell")
        if kind == "push":
            if mode == "hybrid":
                raise Failure("Select TAR or Direct mode for Push.")
            sources = [str(path) for path in self.windows_selection.values()]
            if not sources:
                raise Failure("Add Windows folders for Push.")
            arguments.extend(["--source", *sources, "--destination", "./" + self.target if self.target else "."])
        else:
            sources = self.archive_selection()
            if not sources:
                raise Failure("Select backup archives in the Backup archives tab.")
            arguments.extend(["--select", *["./" + path for path in selections(sources)]])
            if self.target:
                arguments.extend(["--destination", "./" + self.target])
        if self.verify_hashes.get():
            arguments.append("--verify-restored")
        if self.overwrite.get():
            arguments.append("--overwrite")
        return arguments, sources, "/" + self.target if self.target else "Shared storage root"

    def run_arguments(self, title, arguments, on_success=None):
        args = self.parser.parse_args(arguments)
        self.start(title, lambda: execute(args), on_success)

    def hint(self, message):
        self.status.set(message)


def launch(adb="adb", serial=None):
    window = tk.Tk()
    Workspace(window, adb, serial)
    window.mainloop()
