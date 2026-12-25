#!/usr/bin/env python3
"""Un telefono de pega: hace de `kmtpd`, el servicio de KDE, con lo que hay en una carpeta, y deja en otra lo que el sistema diria de un
aparato enchufado. Para las pruebas: `telefono.py CARPETA USB`, y el programa con DOCFILES_USB=USB.

En CARPETA/.orden se puede escribir: `bloqueado`, `suelto` (desenchufado), `lento` (10 MB/s y 3 ms por archivo) o `viejo` (sin listas poco a poco)."""
import os, sys, time
import dbus, dbus.service, dbus.mainloop.glib
from gi.repository import GLib

ROOT, USB = map(os.path.abspath, sys.argv[1:3])
NAME, TOP = "org.kde.kmtpd5", "/modules/kmtpd"
SYS = "sys/devices/pci0000:00/0000:00:14.0/usb1/1-2"
FILE = "(uuustxs)"
ids, devnum = {}, 5


def order():
    try:
        return open(ROOT + "/.orden").read().split()
    except OSError:
        return []


def plug():
    global devnum
    devnum += 1
    d = f"{USB}/{SYS}"
    os.makedirs(d, exist_ok=True)
    os.makedirs(f"{USB}/sys/bus/usb/devices", exist_ok=True)
    os.makedirs(f"{USB}/run/udev/data", exist_ok=True)
    for f, t in (("busnum", 1), ("devnum", devnum), ("product", "SAMSUNG_Android"), ("manufacturer", "SAMSUNG")):
        open(f"{d}/{f}", "w").write(f"{t}\n")
    link = f"{USB}/sys/bus/usb/devices/1-2"
    if not os.path.lexists(link):
        os.symlink(f"../../../../{SYS}", link)
    open(f"{USB}/run/udev/data/c189:{devnum - 1}", "w").write("E:ID_MTP_DEVICE=1\nE:ID_MEDIA_PLAYER=1\n")


def unplug():
    try:
        os.remove(f"{USB}/sys/bus/usb/devices/1-2")
    except OSError:
        pass


def row(p):
    s = os.stat(p)
    i = ids.setdefault(p, len(ids) + 1)
    d = os.path.isdir(p)
    return (dbus.UInt32(i), dbus.UInt32(0), dbus.UInt32(1), os.path.basename(p), dbus.UInt64(0 if d else s.st_size), dbus.Int64(int(s.st_mtime)), "inode/directory" if d else "application/octet-stream")


NONE = (dbus.UInt32(0), dbus.UInt32(0), dbus.UInt32(0), "", dbus.UInt64(0), dbus.Int64(0), "")


class Err(dbus.DBusException):
    def __init__(self, name):
        super().__init__("no")
        self._dbus_error_name = "org.kde.kmtp.Error." + name


class Lister(dbus.service.Object):
    def __init__(self, bus, path, names):
        super().__init__(bus, path)
        self.names = names

    @dbus.service.signal("org.kde.kmtp.Lister", signature=FILE)
    def entry(self, f): pass

    @dbus.service.signal("org.kde.kmtp.Lister")
    def finished(self): pass

    @dbus.service.method("org.kde.kmtp.Lister")
    def run(self):
        self.step()

    def step(self):
        if not self.names:
            self.finished()
            self.remove_from_connection()
            return False
        if "lento" in order():
            time.sleep(0.003)
        self.entry(row(self.names.pop(0)))
        GLib.idle_add(self.step)
        return False

    @dbus.service.method("org.kde.kmtp.Lister")
    def abort(self):
        self.names = []
        log("abort")


def log(*a):
    print(*a, flush=True)


class Storage(dbus.service.Object):
    n = 0

    def __init__(self, bus, path, folder, name):
        super().__init__(bus, path)
        self.bus, self.folder, self.name = bus, folder, name

    def at(self, p):
        return os.path.join(self.folder, p.strip("/"))

    @dbus.service.method(dbus.PROPERTIES_IFACE, "ss", "v")
    def Get(self, _, k):
        return {"description": self.name, "maxCapacity": dbus.UInt64(128 << 30), "freeSpaceInBytes": dbus.UInt64(37 << 30)}[k]

    @dbus.service.method("org.kde.kmtp.Storage", "s", "o")
    def getFilesAndFolders2(self, p):
        log("list", p)
        if "viejo" in order():
            raise Err("NotImplemented")
        d = self.at(p)
        if not os.path.exists(d):
            raise Err("NoEntry")
        if not os.path.isdir(d):
            raise Err("NotDirectory")
        Storage.n += 1
        path = f"{TOP}/Lister/{Storage.n}"
        Lister(self.bus, path, [os.path.join(d, x) for x in os.listdir(d) if x != ".orden"])
        return path

    @dbus.service.method("org.kde.kmtp.Storage", "s", "a(uuustxs)i")
    def getFilesAndFolders(self, p):
        log("list-old", p)
        d = self.at(p)
        if not os.path.isdir(d):
            return dbus.Array([], FILE), 2 if os.path.exists(d) else 1
        return dbus.Array([row(os.path.join(d, x)) for x in os.listdir(d)], FILE), 0

    @dbus.service.method("org.kde.kmtp.Storage", "s", FILE)
    def getFileMetadata(self, p):
        return row(self.at(p)) if os.path.exists(self.at(p)) else NONE

    @dbus.service.signal("org.kde.kmtp.Storage", signature="tt")
    def copyProgress(self, a, b): pass

    @dbus.service.signal("org.kde.kmtp.Storage", signature="i")
    def copyFinished(self, r): pass

    def copy(self, a, b, n):
        done = 0
        # Como libmtp: mientras copia, el servicio no atiende a nadie.
        while True:
            c = os.read(a, 1 << 18)
            if not c:
                break
            os.write(b, c)
            done += len(c)
            if "lento" in order():
                time.sleep(len(c) / 10e6)
            self.copyProgress(done, n)
            self.bus.flush()
            if "suelto" in order():
                unplug()
                self.copyFinished(1)
                return False
        self.copyFinished(0)
        log("copied", done)
        return False

    @dbus.service.method("org.kde.kmtp.Storage", "hs", "i")
    def getFileToFileDescriptor(self, fd, p):
        log("get", p)
        if not os.path.isfile(self.at(p)):
            return 1
        out, src = fd.take(), os.open(self.at(p), os.O_RDONLY)

        def go():
            self.copy(src, out, os.fstat(src).st_size)
            os.close(src), os.close(out)
            return False
        GLib.idle_add(go)
        return 0

    @dbus.service.method("org.kde.kmtp.Storage", "hs", "i")
    def sendFileFromFileDescriptor(self, fd, p):
        log("send", p)
        if not os.path.isdir(os.path.dirname(self.at(p))):
            return 2
        src = fd.take()

        def go():
            os.lseek(src, 0, 0)
            out = os.open(self.at(p), os.O_WRONLY | os.O_CREAT | os.O_EXCL)
            self.copy(src, out, os.fstat(src).st_size)
            os.close(src), os.close(out)
            return False
        GLib.idle_add(go)
        return 0

    @dbus.service.method("org.kde.kmtp.Storage", "ss", "i")
    def setFileName(self, p, n):
        log("rename", p, n)
        a = self.at(p)
        if not os.path.exists(a):
            return 1
        os.rename(a, os.path.join(os.path.dirname(a), n))
        return 0

    @dbus.service.method("org.kde.kmtp.Storage", "s", "i")
    def createFolder(self, p):
        log("mkdir", p)
        if os.path.exists(self.at(p)):
            return -1
        os.mkdir(self.at(p))
        return -1294967296  # Un numero grande, que en KDE sale negativo.

    @dbus.service.method("org.kde.kmtp.Storage", "s", "i")
    def deleteObject(self, p):
        log("delete", p)
        a = self.at(p)
        os.rmdir(a) if os.path.isdir(a) else os.remove(a)
        return 0


class Device(dbus.service.Object):
    def __init__(self, bus, path):
        super().__init__(bus, path)
        self.path = path

    @dbus.service.method(dbus.PROPERTIES_IFACE, "ss", "v")
    def Get(self, _, k):
        return {"udi": "/org/kde/solid/udev/" + SYS, "friendlyName": "Galaxy de David"}[k]

    @dbus.service.method("org.kde.kmtp.Device", "", "ao")
    def listStorages(self):
        return dbus.Array([] if "bloqueado" in order() else [self.path + "/storage0", self.path + "/storage1"], "o")


class Daemon(dbus.service.Object):
    @dbus.service.method("org.kde.kmtp.Daemon", "", "ao")
    def listDevices(self):
        log("devices", *order())
        return dbus.Array([] if "suelto" in order() else [TOP + "/device0"], "o")


dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName(NAME, bus)
keep = [Daemon(bus, TOP), Device(bus, TOP + "/device0")]
for i, (d, n) in enumerate((("interna", "Almacenamiento interno"), ("sd", "Tarjeta SD"))):
    os.makedirs(f"{ROOT}/{d}", exist_ok=True)
    keep.append(Storage(bus, f"{TOP}/device0/storage{i}", f"{ROOT}/{d}", n))
plug()
state = {"was": order()}


def watch():
    now = order()
    if now != state["was"]:
        # Al dar permiso, el telefono se vuelve a conectar.
        if "suelto" in now:
            unplug()
        elif "bloqueado" in state["was"] or "suelto" in state["was"]:
            unplug()
            plug()
        state["was"] = now
    return True


GLib.timeout_add(200, watch)
log("listo")
GLib.MainLoop().run()
