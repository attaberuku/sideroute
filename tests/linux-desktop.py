"""Offscreen checks in a disposable installation with no routing commands."""
import os
import sys
os.environ["XDG_CURRENT_DESKTOP"] = "test"
os.environ["XDG_SESSION_TYPE"] = "test"
sys.path.insert(0, "/usr/local/share/sideroute")
import desktop as ui
import shortcuts
from unittest.mock import patch
from x11 import accelerator, X11

assert accelerator("<Primary><Alt>t") == {"ctrl", "alt", "t"}
assert accelerator("<Shift><Super>F10") == {"shift", "meta", "f10"}
assert accelerator("<Alt><Control>k") == {"ctrl", "alt", "k"}

assert shortcuts.valid(shortcuts.RECOMMENDED)
assert shortcuts.valid("Ctrl+Shift+K")
for invalid in ("V", "Shift+V", "Meta+L", "Alt+F4", "Ctrl+Ctrl+X", "Alt+Ctrl+F5", "Ctrl+Alt+F4", "Alt+Tab"):
    assert not shortcuts.valid(invalid)

app = ui.QApplication([])
ui.Desktop.refresh = lambda self: None
ui.Desktop.run = lambda *args: None
ui.catalog = lambda: {name.lower(): (name, "") for name in ("Firefox", "Brave", "Spotify")}
window = ui.Desktop()
calls = []
window.run = lambda args, *a, **kw: calls.append(args)
window.render(dict(health="connected", warp=True, active={"/firefox": ["Firefox", 0]},
                   available={"/brave": ["Brave", 4120], "/spotify": ["Spotify", 6452],
                              "/agent": ["Background", 3120]}))
window.show()
app.processEvents()
assert not window.grab().isNull()
labels = (window.active_title.text(), window.available.accessibleName(), window.search.placeholderText())
assert labels == ui.t(("Using Sideroute", "Other running apps", "Find an app…"),
                      ("Sideroute kullananlar", "Çalışan diğer uygulamalar", "Uygulama ara…"))
assert labels[1] == window.available_title.text()
assert labels[1] in [a.text() for a in window.menu.actions()]
assert not window.findChildren(ui.QPlainTextEdit)
assert {ui.DETAILS, ui.ADVANCED} <= {b.text() for b in window.findChildren(ui.QPushButton)}
assert window.available.count() == 2
assert "6452" not in window.available.item(1).text()
assert window.active.item(0).checkState() == ui.Qt.CheckState.Checked
window.search.setText("spot")
assert window.available.item(0).isHidden() and not window.available.item(1).isHidden()
window.available.itemClicked.emit(window.available.item(1))
window.active.itemClicked.emit(window.active.item(0))
entries = [a for a in window.menu.actions() if a.isCheckable()]
assert [a.isChecked() for a in entries] == [True, False, False]
assert all(not a.icon().isNull() for a in entries)
assert entries[1].text() == "Brave"
entries[1].trigger()
advanced = next(a.menu() for a in window.menu.actions() if a.text() == ui.ADVANCED)
for text in (ui.WARP, ui.REPORT, ui.OFF, ui.QUIT):
    next(a for a in advanced.actions() if a.text() == text).trigger()
assert calls == [["select", "/spotify"], ["forget", "/firefox"], ["select", "/brave"],
                 ["/usr/local/bin/sideroute-helper", "pair"], ["report"], ["off"], ["pause"]]
# Extended UI checks. Never start the helper, ask for authorization or change a route.
ui.CLI = "/bin/true"
assert window.search.accessibleName() == window.search.placeholderText()
window.search.clear()
for health in ("unknown", "unpaired", "broken", "down", "waiting", "stale", "connected"):
    window.render(dict(health=health, warp=False, active={}, available={}))
    app.processEvents()
    assert window.setup.isVisible() == (health == "unpaired")
    assert window.hint.isVisible()
    assert window.banner.title.text()
# Preserve the focused app and the partly scrolled top row when an app closes.
rows = {f"image:{i}": [f"App {i:03} " + "Ğ" * 80, i] for i in range(100)}
def render_apps():
    window.render(dict(health="connected", warp=True, active={}, available=rows.copy()))
    app.processEvents()
render_apps()
heading = ui.t("Running apps", "Çalışan uygulamalar")
assert window.available_title.text() == window.available.accessibleName() == heading
assert heading in [a.text() for a in window.menu.actions()]
quick = [a for a in window.menu.actions() if a.isCheckable()]
assert 0 < len(quick) <= 12
assert len(quick[0].text()) < len(quick[0].toolTip())
assert any(a.text() == ui.t("All apps…", "Tüm uygulamalar…") for a in window.menu.actions())
view = window.available
view.setCurrentRow(35)
view.verticalScrollBar().setValue(32 * ui.ROW + 3)
before = view.itemAt(2, 0).text()
selected = view.currentItem().text()
del rows["image:10"]
render_apps()
assert view.itemAt(2, 0).text() == before
assert view.currentItem().text() == selected
assert view.currentItem().data(ui.ROLE.AccessibleTextRole).endswith(ui.t("Off", "Kapalı"))
# Closing while the refresh process is still starting must leave the chooser alive.
window.details()
dialog = window.findChild(ui.QDialog)
dialog.reject()
app.processEvents()
assert window.isVisible()
# An unavailable service cannot leave stale toggle actions behind.
window.problem()
assert not any(a.isCheckable() for a in window.menu.actions())

# An uninstall can interrupt the Advanced options menu on Wayland.
window.options.popup(window.mapToGlobal(window.rect().center()))
app.processEvents()
assert app.activePopupWidget() == window.options
with patch.object(ui.QApplication, "exit") as leave:
    window.stop()
    leave.assert_called_once_with(0)
assert not window.options.isVisible()

# A conflict on Plasma must leave the old key in place without writing.
backend = shortcuts.Plasma()
with patch.object(backend, "read", return_value=[ui.QKeySequence("Ctrl+Shift+K")]), \
     patch.object(shortcuts, "accel", return_value=False) as call:
    assert not backend.change("Ctrl+Shift+J")
    assert [c.args[0] for c in call.call_args_list] == ["isGlobalShortcutAvailable"]
    assert backend.current == "Ctrl+Shift+K"

# A compositor binding can be invisible to XGrabKey. Do not touch the
# working grab, even briefly, when GNOME reports a reserved shortcut.
x11 = X11.__new__(X11)
x11.binding = (55, 72)
x11.current = shortcuts.RECOMMENDED
with patch.object(x11, "combo", return_value=(28, 12)), \
     patch("x11.gnome_reserved", return_value=True), \
     patch.object(x11, "acquire") as acquire, patch.object(x11, "drop") as drop:
    assert not x11.change("Ctrl+Alt+T")
    assert x11.binding == (55, 72) and x11.current == shortcuts.RECOMMENDED
    acquire.assert_not_called()
    drop.assert_not_called()
