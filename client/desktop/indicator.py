"""Let Plasma position the menu, even without a visible Wayland surface.

QSystemTrayIcon always exports ItemIsMenu=false. Plasma then calls Activate
on left click, but a Wayland client cannot position a popup at the panel.
Export the same QActions through StatusNotifierItem and DBusMenu instead.
"""
from gi.repository import Gio, GLib
from PyQt6.QtCore import QBuffer, QIODevice, QTimer

ITEM = "org.kde.StatusNotifierItem"
MENU = "com.canonical.dbusmenu"
WATCHER = "org.kde.StatusNotifierWatcher"
V = GLib.Variant
SPEC = Gio.DBusNodeInfo.new_for_xml(f"""
<node>
 <interface name="{ITEM}">
  <property name="Category" type="s" access="read"/>
  <property name="Id" type="s" access="read"/>
  <property name="Title" type="s" access="read"/>
  <property name="Status" type="s" access="read"/>
  <property name="IconName" type="s" access="read"/>
  <property name="IconPixmap" type="a(iiay)" access="read"/>
  <property name="ItemIsMenu" type="b" access="read"/>
  <property name="Menu" type="o" access="read"/>
  <signal name="NewIcon"/>
  <signal name="NewTitle"/>
 </interface>
 <interface name="{MENU}">
  <property name="Version" type="u" access="read"/>
  <method name="GetLayout">
   <arg type="i"/><arg type="i"/><arg type="as"/>
   <arg type="u" direction="out"/><arg type="(ia{{sv}}av)" direction="out"/>
  </method>
  <method name="AboutToShow"><arg type="i"/><arg type="b" direction="out"/></method>
  <method name="Event"><arg type="i"/><arg type="s"/><arg type="v"/><arg type="u"/></method>
  <signal name="LayoutUpdated"><arg type="u"/><arg type="i"/></signal>
 </interface>
</node>""")


class Indicator:
    def __init__(self, menu):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.menu = menu
        self.title = "Sideroute"
        self.icons = []
        self.tree = {}
        self.revision = 0
        self.actions = {}
        self.next_id = 1
        for path, interface in zip(("/StatusNotifierItem", "/Menu"), SPEC.interfaces):
            self.bus.register_object(path, interface, self.call, self.prop, None)

    def register(self):
        self.bus.call(WATCHER, "/StatusNotifierWatcher", WATCHER, "RegisterStatusNotifierItem",
                      V("(s)", ("/StatusNotifierItem",)), None, Gio.DBusCallFlags.NONE, 2000, None)

    def update(self, icon, title):
        self.title = "Sideroute · " + title
        self.icons = []
        for size in (22, 32, 48):
            image = icon.pixmap(size, size).toImage()
            image = image.convertToFormat(image.Format.Format_RGBA8888)
            rgba = image.constBits().asstring(image.sizeInBytes())
            argb = bytearray(len(rgba))
            for i in range(4):
                argb[i::4] = rgba[(i - 1) % 4::4]
            self.icons.append((image.width(), image.height(), bytes(argb)))
        for signal in ("NewIcon", "NewTitle"):
            self.bus.emit_signal(None, "/StatusNotifierItem", ITEM, signal, None)
        # Never recycle an ID from a menu that may still be open on the panel.
        self.actions = {}
        self.tree = {}
        self.layout(0, self.menu)
        self.revision += 1
        self.bus.emit_signal(None, "/Menu", MENU, "LayoutUpdated", V("(ui)", (self.revision, 0)))

    def prop(self, bus, sender, path, interface, name):
        if name == "IconPixmap":
            return V("a(iiay)", self.icons)
        return {"Category": V("s", "ApplicationStatus"), "Id": V("s", "sideroute"),
                "Title": V("s", self.title), "Status": V("s", "Active"),
                "IconName": V("s", ""), "ItemIsMenu": V("b", True),
                "Menu": V("o", "/Menu"), "Version": V("u", 4)}[name]

    def layout(self, parent, menu):
        children = []
        for action in menu.actions():
            idx = self.next_id
            self.next_id += 1
            self.actions[idx] = action
            props = {"label": V("s", action.text().replace("_", "__").replace("&&", "&")),
                     "enabled": V("b", action.isEnabled())}
            if action.isSeparator():
                props["type"] = V("s", "separator")
            if action.isCheckable():
                props["toggle-type"] = V("s", "checkmark")
                props["toggle-state"] = V("i", int(action.isChecked()))
            if not action.icon().isNull():
                buffer = QBuffer()
                buffer.open(QIODevice.OpenModeFlag.WriteOnly)
                action.icon().pixmap(20, 20).save(buffer, "PNG")
                props["icon-data"] = V("ay", bytes(buffer.data()))
            if action.menu():
                props["children-display"] = V("s", "submenu")
                self.layout(idx, action.menu())
            children.append(V("(ia{sv}av)", (idx, props, self.tree.get(idx, []))))
        self.tree[parent] = children

    def call(self, bus, sender, path, interface, method, args, reply):
        idx = args[0]
        if method == "GetLayout":
            props = {"children-display": V("s", "submenu")}
            reply.return_value(V("(u(ia{sv}av))", (self.revision, (idx, props, self.tree.get(idx, [])))))
        elif method == "AboutToShow":
            reply.return_value(V("(b)", (False,)))
        elif method == "Event":
            reply.return_value(None)
            if args[1] == "clicked" and idx in self.actions:
                QTimer.singleShot(0, lambda: self.actions[idx].trigger() if idx in self.actions and self.menu.isEnabled() else None)
