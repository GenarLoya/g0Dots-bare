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
import os
import re
import subprocess
import sys
import time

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




def notify(title, body="", ok=True):
    # Sin daemon/libnotify instalado no debe romper la acción.
    try:
        subprocess.run(["notify-send", "-a", "WiFi", "-i",
                        "network-wireless" if ok else "dialog-error",
                        "-u", "normal" if ok else "critical", title, body])
    except FileNotFoundError:
        pass


def reopen_menu():
    # Pequeña pausa para que la ventana anterior de Walker termine de cerrarse
    # (si no, close_when_open podría cerrar el menú recién abierto).
    if os.environ.get("MENU_NO_REOPEN"):  # panel de gpui-shell: no reabrir Walker
        return
    subprocess.Popen(["sh", "-c", "sleep 0.2; exec walker -m menus:wifi"],
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     start_new_session=True)


ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")


def last_line(r):
    """Última línea útil de la salida de iwctl, sin códigos de color."""
    out = ANSI.sub("", r.stdout + r.stderr)
    lines = [l.strip() for l in out.splitlines() if l.strip()]
    return lines[-1] if lines else ""


def connected_to(name):
    objs = objects()
    _, _, st = station(objs)
    net = st.get("ConnectedNetwork")
    return bool(net) and objs[net][f"{IWD}.Network"]["Name"] == name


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


def show_loading(name):
    """Ventana compacta de Walker con "Connecting to …" mientras iwd autentica."""
    p = subprocess.Popen(["walker", "--dmenu", "--nosearch", "--nohints", "--hideqa",
                          "--width", "420", "--height", "1"],
                         stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                         text=True, start_new_session=True)
    p.stdin.write(f"󰤨  Connecting to {name}…\n")
    p.stdin.close()
    return p


def close_loading(p):
    # Si el usuario no la cerró ya (Esc), se cierra para dar paso al menú.
    if p.poll() is None:
        subprocess.run(["walker", "--close"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            p.wait(timeout=2)
        except subprocess.TimeoutExpired:
            p.kill()


def cmd_connect(npath):
    objs = objects()
    _, dev, _ = station(objs)
    net = objs[npath][f"{IWD}.Network"]
    name = net["Name"]

    if net.get("KnownNetwork") or net["Type"] == "open":
        # Sin contraseña: el menú sigue abierto (lo refresca Walker).
        r = subprocess.run(["iwctl", "station", dev["Name"], "connect", name], capture_output=True, text=True)
    else:
        pw = subprocess.run(["walker", "--password", "--inputonly", "--nohints",
                             "--height", "1", "--width", "420", "-p", f"Password for {name}"],
                            capture_output=True, text=True).stdout.rstrip("\n")
        if not pw:  # cancelado: volver al menú sin notificar
            reopen_menu()
            return
        # Mientras iwd autentica se muestra "Connecting to …"; al terminar,
        # bien o mal, se cierra y se vuelve al menú de WiFi.
        time.sleep(0.2)
        loading = show_loading(name)
        r = subprocess.run(["iwctl", "--passphrase", pw, "station", dev["Name"], "connect", name],
                           capture_output=True, text=True)
        close_loading(loading)
        reopen_menu()

    # El resultado llega como notificación.
    if r.returncode == 0 or connected_to(name):
        notify(f"Connected to {name}")
    else:
        notify(f"Could not connect to {name}", last_line(r) or "Wrong password or network out of range", ok=False)


def cmd_forget(npath):
    objs = objects()
    net = objs[npath][f"{IWD}.Network"]
    if net.get("KnownNetwork"):
        call(net["KnownNetwork"], "KnownNetwork", "Forget")
        notify(f"Forgot {net['Name']}")


def cmd_disconnect():
    objs = objects()
    spath, _, st = station(objs)
    name = objs[st["ConnectedNetwork"]][f"{IWD}.Network"]["Name"] if st.get("ConnectedNetwork") else ""
    call(spath, "Station", "Disconnect")
    notify(f"Disconnected from {name}" if name else "Disconnected")


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    cmd, args = sys.argv[1], sys.argv[2:]
    if cmd == "list":
        cmd_list()
    elif cmd == "status":
        cmd_status()
    elif cmd == "connect":
        cmd_connect(args[0])
    elif cmd == "forget":
        cmd_forget(args[0])
    elif cmd == "disconnect":
        cmd_disconnect()
    elif cmd == "scan":
        objs = objects()
        spath, _, _ = station(objs)
        call(spath, "Station", "Scan")
        notify("Scanning for WiFi networks…", "Reopen the menu in a few seconds")
    elif cmd == "toggle":
        objs = objects()
        dpath, dev, _ = station(objs)
        on = not dev.get("Powered")
        subprocess.run(["busctl", "set-property", IWD, dpath, f"{IWD}.Device", "Powered", "b",
                        "true" if on else "false"], check=True)
        notify("WiFi on" if on else "WiFi off")
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
