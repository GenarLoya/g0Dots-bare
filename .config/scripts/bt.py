#!/usr/bin/env python3
"""Bluetooth vía BlueZ para el menú de Walker/Elephant (menus:bluetooth).

Uso:
  bt.py list               -> TSV: mac, nombre, icono, emparejado, conectado, confiable
  bt.py status             -> TSV: adaptador, encendido, escaneando
  bt.py connect <mac>      -> conecta (empareja y confía antes si hace falta)
  bt.py disconnect <mac>
  bt.py forget <mac>       -> elimina el dispositivo
  bt.py scan | toggle
Notifica el resultado con notify-send y, tras conectar, vuelve a abrir el menú.
"""
import json
import os
import re
import subprocess
import sys

MAC_NAME = re.compile(r"^([0-9A-F]{2}[-:]){5}[0-9A-F]{2}$", re.I)


def notify(title, body="", ok=True):
    # Sin daemon/libnotify instalado no debe romper la acción.
    try:
        subprocess.run(["notify-send", "-a", "Bluetooth", "-i",
                        "bluetooth-active" if ok else "dialog-error",
                        "-u", "normal" if ok else "critical", title, body])
    except FileNotFoundError:
        pass


def reopen_menu():
    # Pequeña pausa para que la ventana anterior de Walker termine de cerrarse
    # (si no, close_when_open podría cerrar el menú recién abierto).
    if os.environ.get("MENU_NO_REOPEN"):  # panel de gpui-shell: no reabrir Walker
        return
    subprocess.Popen(["sh", "-c", "sleep 0.2; exec walker -m menus:bluetooth"],
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     start_new_session=True)


ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")


def last_line(out):
    """Última línea útil de la salida de bluetoothctl, sin códigos de color."""
    lines = [l.strip() for l in ANSI.sub("", out).splitlines() if l.strip()]
    return lines[-1] if lines else ""


def btctl(*args, timeout=30):
    try:
        r = subprocess.run(["bluetoothctl", *args], capture_output=True, text=True, timeout=timeout)
        return r.returncode == 0, (r.stdout + r.stderr)
    except subprocess.TimeoutExpired:
        return False, "timeout"


def objects():
    out = subprocess.run(["busctl", "--json=short", "call", "org.bluez", "/",
                          "org.freedesktop.DBus.ObjectManager", "GetManagedObjects"],
                         capture_output=True, text=True, check=True).stdout
    objs = {}
    for path, ifaces in json.loads(out)["data"][0].items():
        objs[path] = {i: {k: v["data"] for k, v in props.items()} for i, props in ifaces.items()}
    return objs


def adapter(objs):
    for path, ifaces in objs.items():
        if "org.bluez.Adapter1" in ifaces:
            return path, ifaces["org.bluez.Adapter1"]
    sys.exit("bluez: no Bluetooth adapter found")


def devices(objs):
    for ifaces in objs.values():
        dev = ifaces.get("org.bluez.Device1")
        if dev:
            yield dev


def name_of(mac):
    for dev in devices(objects()):
        if dev["Address"] == mac:
            return dev.get("Alias") or mac
    return mac


def cmd_list():
    objs = objects()
    rows = []
    for dev in devices(objs):
        name = dev.get("Alias") or dev.get("Name") or dev["Address"]
        paired = bool(dev.get("Paired"))
        # Ocultamos los dispositivos sin nombre (solo MAC) que no estén emparejados.
        if not paired and MAC_NAME.match(name):
            continue
        rows.append((not dev.get("Connected"), not paired, -(dev.get("RSSI") or -999), name,
                     [dev["Address"], name.replace("\t", " "), dev.get("Icon", ""),
                      str(int(paired)), str(int(bool(dev.get("Connected")))),
                      str(int(bool(dev.get("Trusted"))))]))
    # Orden: conectados, emparejados, y luego por intensidad de señal.
    for row in sorted(rows):
        print("\t".join(row[-1]))


def cmd_status():
    _, ad = adapter(objects())
    print("\t".join([ad.get("Alias", "hci0"), str(int(bool(ad.get("Powered")))),
                     str(int(bool(ad.get("Discovering"))))]))


def cmd_connect(mac):
    name = name_of(mac)
    dev = next((d for d in devices(objects()) if d["Address"] == mac), {})
    # El menú sigue abierto (no hay contraseña); el resultado llega como notificación.
    if not dev.get("Paired"):
        ok, out = btctl("pair", mac, timeout=40)
        if not ok:
            notify(f"Could not pair with {name}", last_line(out), ok=False)
            return
        btctl("trust", mac)
    ok, out = btctl("connect", mac, timeout=30)
    if ok:
        notify(f"Connected to {name}")
    else:
        notify(f"Could not connect to {name}", last_line(out), ok=False)


def cmd_simple(action, mac):
    name = name_of(mac)
    cmd, done, fail = {
        "disconnect": ("disconnect", f"Disconnected from {name}", f"Could not disconnect from {name}"),
        "forget": ("remove", f"Forgot {name}", f"Could not forget {name}"),
    }[action]
    ok, out = btctl(cmd, mac)
    notify(done if ok else fail, "" if ok else last_line(out), ok=ok)


def cmd_scan():
    notify("Scanning for Bluetooth devices…", "Reopen the menu in a few seconds")
    # Escaneo en segundo plano; el menú se refresca al volver a abrirlo.
    subprocess.Popen(["bluetoothctl", "--timeout", "15", "scan", "on"],
                     stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                     start_new_session=True)


def cmd_toggle():
    _, ad = adapter(objects())
    on = not ad.get("Powered")
    ok, out = btctl("power", "on" if on else "off")
    notify(("Bluetooth on" if on else "Bluetooth off") if ok else "Could not change Bluetooth power",
           "" if ok else last_line(out), ok=ok)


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
    elif cmd in ("disconnect", "forget"):
        cmd_simple(cmd, args[0])
    elif cmd == "scan":
        cmd_scan()
    elif cmd == "toggle":
        cmd_toggle()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    os.environ.setdefault("LC_ALL", "C")
    main()
