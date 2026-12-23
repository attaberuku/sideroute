"""An independent XCB connection. Never grab keys in an Xwayland session."""
import ctypes as c
import os
from PyQt6.QtCore import QSocketNotifier, Qt
from PyQt6.QtGui import QKeySequence


def accelerator(text):
    # GNOME stores accelerators as <Primary><Alt>t. Compare the modifiers
    # independent of order, using only the keys supported by the recorder.
    aliases = {"primary": "ctrl", "control": "ctrl", "super": "meta", "mod1": "alt"}
    parts = text.lower().replace("<", "").split(">")
    return {aliases.get(part, part) for part in parts}


def gnome_reserved(text):
    # Mutter can own a chord through XInput even when core XGrabKey succeeds.
    # Check the user's configured accelerators too, including custom launchers.
    if "GNOME" not in os.getenv("XDG_CURRENT_DESKTOP", "").split(":"):
        return False
    from gi.repository import Gio
    source = Gio.SettingsSchemaSource.get_default()
    wanted = set(text.lower().split("+"))
    media = "org.gnome.settings-daemon.plugins.media-keys"
    for name in ("org.gnome.desktop.wm.keybindings", "org.gnome.mutter.keybindings",
                 "org.gnome.shell.keybindings", media):
        schema = source.lookup(name, True) if source else None
        if not schema:
            continue
        settings = Gio.Settings.new_full(schema, None, None)
        for key in schema.list_keys():
            value = settings.get_value(key)
            if value.get_type_string() == "as" and any(accelerator(v) == wanted for v in value.unpack()):
                return True
        if name == media and schema.has_key("custom-keybindings"):
            custom = source.lookup(media + ".custom-keybinding", True)
            for path in settings["custom-keybindings"]:
                if custom and path.startswith("/") and path.endswith("/") and "//" not in path:
                    if accelerator(Gio.Settings.new_full(custom, None, path)["binding"]) == wanted:
                        return True
    return False


class Iterator(c.Structure):
    _fields_ = [("data", c.c_void_p), ("remaining", c.c_int), ("index", c.c_int)]


def function(lib, name, result, *args):
    f = getattr(lib, name)
    f.restype, f.argtypes = result, args
    return f


class X11:
    """Checked passive grabs fail synchronously if any lock state is taken."""

    def __init__(self, parent, activated):
        x = c.CDLL("libxcb.so.1")
        symbols = c.CDLL("libxcb-keysyms.so.1")
        res = c.CDLL("libxcb-res.so.0")
        ptr, word, byte, short = c.c_void_p, c.c_uint32, c.c_uint8, c.c_uint16
        self.free = function(c.CDLL(None), "free", None, ptr)
        self.disconnect = function(x, "xcb_disconnect", None, ptr)
        self.flush = function(x, "xcb_flush", c.c_int, ptr)
        self.poll = function(x, "xcb_poll_for_event", ptr, ptr)
        self.grab = function(x, "xcb_grab_key_checked", word, ptr, byte, word, short, byte, byte, byte)
        self.ungrab = function(x, "xcb_ungrab_key", word, ptr, byte, word, short)
        self.error = function(x, "xcb_request_check", ptr, ptr, word)
        self.symbols = function(symbols, "xcb_key_symbols_alloc", ptr, ptr)
        self.release = function(symbols, "xcb_key_symbols_free", None, ptr)
        self.keycodes = function(symbols, "xcb_key_symbols_get_keycode", ptr, ptr, word)
        self.focus = function(x, "xcb_get_input_focus", word, ptr)
        self.focus_reply = function(x, "xcb_get_input_focus_reply", ptr, ptr, word, ptr)
        self.query = function(res, "xcb_res_query_client_ids", word, ptr, word, ptr)
        self.query_reply = function(res, "xcb_res_query_client_ids_reply", ptr, ptr, word, ptr)
        self.conn = function(x, "xcb_connect", ptr, ptr, ptr)(None, None)
        fd = function(x, "xcb_get_file_descriptor", c.c_int, ptr)(self.conn)
        if fd < 0:
            self.disconnect(self.conn)
            raise OSError("X11 unavailable")
        setup = function(x, "xcb_get_setup", ptr, ptr)(self.conn)
        roots = function(x, "xcb_setup_roots_iterator", Iterator, ptr)(setup)
        self.root = word.from_address(roots.data).value
        self.notifier = QSocketNotifier(fd, QSocketNotifier.Type.Read, parent)
        self.notifier.activated.connect(self.events)
        self.activated = activated
        self.binding = None
        self.current = ""
        self.pressed = False
        self.released_at = None

    def close(self):
        self.notifier.setEnabled(False)
        self.disconnect(self.conn)

    def combo(self, text):
        seq = QKeySequence.fromString(text)
        key = seq[0].key().value
        # Convert Qt Latin letters, digits and function keys to X keysyms.
        if Qt.Key.Key_F1.value <= key <= Qt.Key.Key_F11.value:
            key = key - Qt.Key.Key_F1.value + 0xffbe
        elif 65 <= key <= 90:
            key += 32
        table = self.symbols(self.conn)
        if not table:
            return None
        codes = self.keycodes(table, key)
        code = c.c_ubyte.from_address(codes).value if codes else 0
        self.free(codes)
        self.release(table)
        mask = sum(bit for name, bit in (("Shift", 1), ("Ctrl", 4), ("Alt", 8), ("Meta", 64))
                   if name + "+" in text)
        return (code, mask) if code else None

    def acquire(self, combo):
        code, mods = combo
        acquired = []
        for lock in (0, 2, 16, 18):  # Caps Lock and Num Lock
            cookie = self.grab(self.conn, 0, self.root, mods | lock, code, 1, 1)
            error = self.error(self.conn, cookie)
            if error:
                self.free(error)
                self.drop(combo, acquired)
                return False
            acquired.append(lock)
        return True

    def drop(self, combo, locks=(0, 2, 16, 18)):
        if combo:
            for lock in locks:
                self.ungrab(self.conn, combo[0], self.root, combo[1] | lock)
            self.flush(self.conn)

    def change(self, text, save=None, probe=False):
        combo = self.combo(text) if text else None
        if text and not combo:
            return False
        changed = combo != self.binding
        if changed and combo and (gnome_reserved(text) or not self.acquire(combo)):
            return False
        try:
            if probe:
                return True
            if save:
                save(text)
        except OSError:
            if changed:
                self.drop(combo)
            raise
        finally:
            if probe and changed:
                self.drop(combo)
        if changed:
            self.drop(self.binding)
        self.binding, self.current = combo, text
        return True

    def owner(self):
        # Ask the X server for the *local client* owning the focused window.
        # A window's _NET_WM_PID is self-reported and can refer to another host.
        reply = self.focus_reply(self.conn, self.focus(self.conn), None)
        if not reply:
            return None
        window = c.c_uint32.from_address(reply + 8).value
        self.free(reply)
        if window <= 1 or window == self.root:
            return None
        spec = (c.c_uint32 * 2)(window, 2)  # XCB_RES_CLIENT_ID_MASK_LOCAL_CLIENT_PID
        result = self.query_reply(self.conn, self.query(self.conn, 1, spec), None)
        if not result:
            return None
        try:
            # XRes 1.2 reply header, then a single ClientIdValue with one PID.
            words = (c.c_uint32 * 3).from_address(result)
            if words[1] >= 4 and words[2] == 1:
                _, mask, length, pid = (c.c_uint32 * 4).from_address(result + 32)
                if mask == 2 and length and 1 < pid < 2**31:
                    return pid
        finally:
            self.free(result)

    def events(self, *_):
        while event := self.poll(self.conn):
            kind, code = (c.c_ubyte * 2).from_address(event)
            timestamp = c.c_uint32.from_address(event + 4).value
            self.free(event)
            if self.binding and code == self.binding[0]:
                if kind == 2 and not self.pressed:
                    self.pressed = True
                    # X11 auto-repeat inserts a release and a press with the same timestamp.
                    if timestamp != self.released_at:
                        self.activated(self.owner())
                elif kind == 3:
                    self.pressed = False
                    self.released_at = timestamp
