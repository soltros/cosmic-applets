"""Desktop adapters. Actions are argument arrays, never shell fragments."""
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import time
from urllib.parse import unquote

home = Path.home()
config = Path(os.getenv("XDG_CONFIG_HOME", home / ".config"))
root = config / "cosmic-applets"
rows = []


def row(label, *actions):
    rows.append(dict(label=str(label), actions=actions))


def run(*cmd, data=None, codes=(0,), raw=False):
    p = sp.run(cmd, input=data, capture_output=True, timeout=45)
    if p.returncode not in codes:
        raise RuntimeError(p.stderr.decode(errors="replace").strip() or f"{cmd[0]} failed")
    return p.stdout if raw else p.stdout.decode(errors="replace").strip()


def launch(*cmd):
    sp.Popen(cmd, stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL,
             start_new_session=True)


def open_path(path):
    launch("gio", "open", str(path))


def places():
    paths = {str(home): "Home"}
    for name in ("Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"):
        if (home / name).is_dir():
            paths[str(home / name)] = name
    for f in (config / "gtk-3.0/bookmarks", config / "gtk-4.0/bookmarks", home / ".gtk-bookmarks"):
        if f.exists():
            for line in f.read_text().splitlines():
                uri, _, name = line.partition(" ")
                if uri:
                    paths[uri] = name or unquote(uri.rstrip("/").split("/")[-1])
    for uri, label in paths.items():
        row(label, ("Open", ["open", uri]))
    row("Recent files", ("Browse", ["open", "recent:///"]))


def devices():
    for item in run("gio", "mount", "-l").splitlines():
        if " -> " in item and "Mount(" in item:
            name, uri = item.split(" -> ", 1)
            row(name.split(": ", 1)[-1], ("Open", ["open", uri]),
                ("Unmount", ["gio", "mount", "-u", uri]))
    disks = json.loads(run("lsblk", "-J", "-o", "PATH,LABEL,FSTYPE,MOUNTPOINT,RM,TRAN"))
    def visit(d, removable=False):
        removable = removable or d["rm"] or d["tran"] == "usb"
        if removable and d["fstype"] and not d["mountpoint"] and d["fstype"] != "swap":
            row(d["label"] or d["path"], ("Mount", ["udisksctl", "mount", "-b", d["path"]]))
        for child in d.get("children", []):
            visit(child, removable)
    for disk in disks["blockdevices"]:
        visit(disk)
    row("Network shares", ("Browse", ["open", "network:///"]))


def controls(label, prefix):
    row(label, ("−", prefix + ["-5%"]), ("+", prefix + ["+5%"]))


def mixer():
    for group in ("sinks", "sources", "sink-inputs"):
        for device in json.loads(run("pactl", "-f", "json", "list", group)):
            if device.get("monitor_of_sink") not in (None, "n/a", 4294967295):
                continue
            kind = group[:-1]
            name = device.get("description") or device["properties"].get("application.name", kind)
            idx = str(device["index"])
            level = next(iter(device["volume"].values()), {}).get("value_percent", "")
            controls(f"{name}  {level}", ["pactl", f"set-{kind}-volume", idx])
            actions = [("Unmute" if device["mute"] else "Mute", ["pactl", f"set-{kind}-mute", idx, "toggle"])]
            if kind != "sink-input":
                actions.append(("Default", ["pactl", f"set-default-{kind}", device["name"]]))
            row({"sink":"Output", "source":"Input","sink-input":"Application"}[kind], *actions)


def quick():
    if shutil.which("wpctl"):
        sink = "@DEFAULT_AUDIO_SINK@"
        row(run("wpctl", "get-volume", sink, codes=(0,1,2)) or "Sound",
            ("−", ["wpctl","set-volume",sink,"5%-"]), ("+", ["wpctl","set-volume","-l","1",sink,"5%+"]),
            ("Mute", ["wpctl","set-mute",sink,"toggle"]))
    if shutil.which("brightnessctl") and any(Path("/sys/class/backlight").iterdir()):
        row("Brightness", ("−", ["brightnessctl","-n","set","5%-"]), ("+",["brightnessctl","set","+5%"]))
    if shutil.which("nmcli"):
        enabled = run("nmcli", "-t", "-f", "WIFI", "radio", codes=(0,8)) == "enabled"
        row("Wi-Fi", ("Turn off" if enabled else "Turn on", ["nmcli","radio","wifi","off" if enabled else "on"]))
    if shutil.which("bluetoothctl"):
        row("Bluetooth", ("On",["bluetoothctl","power","on"]), ("Off",["bluetoothctl","power","off"]))
    for page in ("network","bluetooth","sound","power"):
        row(page.title(), ("Settings", ["launch","cosmic-settings",page]))


def sample():
    ticks = list(map(int,Path("/proc/stat").read_text().splitlines()[0].split()[1:9]))
    net = [line.split(":")[1].split() for line in Path("/proc/net/dev").read_text().splitlines()[2:] if line.split(":")[0].strip()!="lo"]
    return sum(ticks),ticks[3]+ticks[4],sum(int(n[0]) for n in net),sum(int(n[8]) for n in net)


def monitor():
    start = time.monotonic()
    before = sample()
    time.sleep(.35)
    total,idle,rx,tx = [a-b for a,b in zip(sample(),before)]
    elapsed = time.monotonic()-start
    row(f"CPU  {100*(1-idle/max(total,1)):.0f}%")
    mem = {l.split(":")[0]:int(l.split()[1])/1048576 for l in Path("/proc/meminfo").read_text().splitlines()}
    row(f"Memory  {mem['MemTotal']-mem['MemAvailable']:.1f} / {mem['MemTotal']:.1f} GiB")
    for path in Path("/sys/class/drm").glob("card*/device/gpu_busy_percent"):
        row(f"GPU {path.parents[1].name}  {path.read_text().strip()}%")
    if shutil.which("nvidia-smi"):
        for load in run("nvidia-smi","--query-gpu=utilization.gpu","--format=csv,noheader",codes=range(256)).splitlines():
            row("GPU  "+load)
    row(f"↓ {rx/elapsed/1024:.1f} KiB/s     ↑ {tx/elapsed/1024:.1f} KiB/s")
    row("Processes", ("Open",["launch","cosmic-monitor"]))


def updates():
    helper = shutil.which("paru") or shutil.which("yay")
    row("Review full upgrade", ("Terminal",["launch","cosmic-term","-e", *([helper,"-Syu"] if helper else ["sudo","pacman","-Syu"])]))
    for label,cmd in (("Arch",["checkupdates"]),("AUR",[helper,"-Qua"])):
        if not cmd[0] or not shutil.which(cmd[0]):
            row("Install pacman-contrib for Arch checks" if label=="Arch" else "Install yay or paru for AUR checks")
            continue
        try:
            lines = run(*cmd,codes=(0,2) if label=="Arch" else (0,1)).splitlines()
            row(f"{label} · {len(lines)} updates")
            for line in lines:
                row(line)
        except Exception as e:
            row(f"{label} · {e}")


def custom(kind):
    path = root / (kind+".json")
    root.mkdir(parents=True,exist_ok=True)
    if not path.exists():
        with path.open("x") as file:
            json.dump({"Terminal":["cosmic-term"],"Files":["cosmic-files"]} if kind=="commands"
                      else {"Development":[["cosmic-term"],["cosmic-edit"],["cosmic-files"]]}, file, indent=2)
    row("Edit "+path.name, ("Edit",["launch","cosmic-edit",str(path)]))
    try:
        for name,cmd in json.loads(path.read_text()).items():
            group = [cmd] if kind=="commands" else cmd
            if not isinstance(group,list) or not group or not all(isinstance(c,list) and c and all(isinstance(a,str) for a in c) for c in group):
                raise ValueError(f"Invalid argument list for {name}")
            row(name, ("Run" if kind=="commands" else "Launch", ["group",json.dumps(group)]))
    except (AttributeError,ValueError) as e:
        row(f"Configuration error · {e}")


def clipboard():
    row("History uses your existing cliphist database")
    pins = root / "pins"
    if pins.exists():
        for file in sorted(pins.glob("*.clip")):
            row("★ " + file.read_bytes()[:75].decode(errors="replace"),
                ("Copy",["restore",file.stem]),("Unpin",["unpin",file.stem]))
    lines = run("cliphist","list",raw=True).decode(errors="replace").splitlines()
    for line in lines:
        key,sep,preview = line.partition("\t")
        if sep and key.isdigit():
            actions = [("Copy",["copy",key])]
            if "[[ binary data" not in preview:
                actions.append(("Pin",["pin",key]))
            row(preview[:100],*actions)
    if not lines:
        row("No entries. See README for opt-in history setup.")


def act(args):
    if not args:
        return
    op, *rest = args
    if op == "open":
        open_path(rest[0])
    elif op == "launch":
        launch(*rest)
    elif op == "group":
        for cmd in json.loads(rest[0]):
            launch(*cmd)
    elif op in ("copy","pin","restore","unpin"):
        pins = root / "pins"
        path = pins / (rest[0]+".clip")
        if op == "unpin":
            path.unlink()
            return
        data = path.read_bytes() if op=="restore" else run("cliphist","decode",data=(rest[0]+"\t\n").encode(),raw=True)
        if op=="pin":
            import hashlib
            data.decode()
            pins.mkdir(parents=True, exist_ok=True, mode=0o700)
            path = pins / (hashlib.sha256(data).hexdigest()+".clip")
            path.write_bytes(data)
        else:
            sp.run(["wl-copy"],input=data,stdout=sp.DEVNULL,stderr=sp.DEVNULL,check=True,timeout=5)
    else:
        run(*args)


def main(kind,args):
    os.umask(0o077)
    os.environ["LC_ALL"]="C.UTF-8"
    act(args)
    if kind in ("commands","profiles"):
        custom(kind)
    else:
        {"places":places,"devices":devices,"quick":quick,"updates":updates,
         "mixer":mixer,"monitor":monitor,"clipboard":clipboard}[kind]()
    print(json.dumps(rows))


if __name__=="__main__":
    try:
        main(sys.argv[1],json.load(sys.stdin))
    except Exception as error:
        sys.exit(str(error))
