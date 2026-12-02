#!/usr/bin/env python3
"""WiFi vía iwd (D-Bus) para el menú de Walker/Elephant.

Uso:
  wifi.py list              -> TSV: path, ssid, seguridad, señal%, conectada, conocida
  wifi.py status            -> TSV: interfaz, encendida, estado, red conectada
  wifi.py connect <path>    -> conecta (pide contraseña con Walker si es nueva)
  wifi.py forget <path>     -> olvida una red conocida
  wifi.py disconnect | scan | toggle
"""
import json
import subprocess
import sys

IWD = "net.connman.iwd"


def busctl(*args):
    out = subprocess.run(["busctl", "--json=short", *args],
                         capture_output=True, text=True, check=True).stdout
    return json.loads(out) if out.strip() else None


def call(path, iface, method, sig="", *params):
    return busctl("call", IWD, path, f"{IWD}.{iface}", method, *([sig, *params] if sig else []))


def objects():
    data = busctl("call", IWD, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects")
    objs = {}
    for path, ifaces in data["data"][0].items():
        objs[path] = {i: {k: v["data"] for k, v in props.items()} for i, props in ifaces.items()}
    return objs


def station(objs):
    for path, ifaces in objs.items():
        if f"{IWD}.Device" in ifaces:
            dev = ifaces[f"{IWD}.Device"]
            st = ifaces.get(f"{IWD}.Station", {})
            return path, dev, st
    sys.exit("iwd: no WiFi device found")


def notify_fail(msg):
    # Sin daemon de notificaciones: mostramos el error en un menú de Walker.
    subprocess.run(["walker", "--dmenu", "-p", msg], input="OK\n", text=True)


def cmd_list():
    objs = objects()
    spath, _, st = station(objs)
    if not st:
        return
    ordered = call(spath, "Station", "GetOrderedNetworks")["data"][0]
    for npath, signal in ordered:
        net = objs.get(npath, {}).get(f"{IWD}.Network")
        if not net:
            continue
        dbm = signal / 100
        pct = max(0, min(100, int(2 * (dbm + 100))))
        known = 1 if net.get("KnownNetwork") else 0
        conn = 1 if net.get("Connected") else 0
        print("\t".join([npath, net["Name"].replace("\t", " "), net["Type"], str(pct), str(conn), str(known)]))


def cmd_status():
    objs = objects()
    _, dev, st = station(objs)
    connected = ""
    if st.get("ConnectedNetwork"):
        connected = objs[st["ConnectedNetwork"]][f"{IWD}.Network"]["Name"]
    print("\t".join([dev["Name"], "1" if dev.get("Powered") else "0", st.get("State", "off"), connected]))


def cmd_connect(npath):
    objs = objects()
    _, dev, _ = station(objs)
    net = objs[npath][f"{IWD}.Network"]
    name = net["Name"]
    if net.get("KnownNetwork") or net["Type"] == "open":
        r = subprocess.run(["iwctl", "station", dev["Name"], "connect", name], capture_output=True, text=True)
    else:
        pw = subprocess.run(["walker", "--password", "--inputonly", "--nohints",
                             "--height", "1", "--width", "420", "-p", f"Password for {name}"],
                            capture_output=True, text=True).stdout.rstrip("\n")
        if not pw:
            return
        r = subprocess.run(["iwctl", "--passphrase", pw, "station", dev["Name"], "connect", name],
                           capture_output=True, text=True)
    if r.returncode != 0:
        notify_fail(f"Could not connect to {name}")


def cmd_forget(npath):
    objs = objects()
    known = objs[npath][f"{IWD}.Network"].get("KnownNetwork")
    if known:
        call(known, "KnownNetwork", "Forget")


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    cmd, args = sys.argv[1], sys.argv[2:]
    objs = None
    if cmd == "list":
        cmd_list()
    elif cmd == "status":
        cmd_status()
    elif cmd == "connect":
        cmd_connect(args[0])
    elif cmd == "forget":
        cmd_forget(args[0])
    elif cmd in ("disconnect", "scan"):
        objs = objects()
        spath, _, _ = station(objs)
        call(spath, "Station", "Disconnect" if cmd == "disconnect" else "Scan")
    elif cmd == "toggle":
        objs = objects()
        dpath, dev, _ = station(objs)
        new = "false" if dev.get("Powered") else "true"
        subprocess.run(["busctl", "set-property", IWD, dpath, f"{IWD}.Device", "Powered", "b", new], check=True)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
