"""Unprivileged Qt frontend. All process selection and routing policy lives in Rust."""
import configparser
import json
import os
import shlex
import sys
from collections import Counter
from pathlib import Path

from PyQt6.QtCore import QLocale, QPointF, QProcess, QRectF, QSettings, QSize, Qt, QTimer, pyqtSlot
from PyQt6.QtDBus import QDBusConnection, QDBusMessage, QDBusServiceWatcher
from PyQt6.QtGui import (
    QColor, QCursor, QFontDatabase, QIcon, QKeySequence, QPainter, QPainterPath, QPalette, QPen,
    QPixmap, QShortcut, QSyntaxHighlighter, QTextCharFormat,
)
from PyQt6.QtSvg import QSvgRenderer
from PyQt6.QtWidgets import (
    QApplication, QDialog, QFrame, QHBoxLayout, QLabel, QLineEdit, QListWidget, QListWidgetItem,
    QMenu, QMessageBox, QPlainTextEdit, QPushButton, QStyle, QStyledItemDelegate, QSystemTrayIcon,
    QVBoxLayout, QWidget,
)

CLI = "/usr/local/bin/sideroute"
BUS = "io.github.attaberuku.Sideroute.Desktop"


def t(en, tr):
    return tr if QLocale.system().language() == QLocale.Language.Turkish else en


DETAILS = t("Details", "Ayrıntılar")
ADVANCED = t("Advanced options", "Gelişmiş seçenekler")
ROUTE = t("Other running apps", "Çalışan diğer uygulamalar")
REMOVE = t("Using Sideroute", "Sideroute kullananlar")
PAIR = t("Pair with my server", "Sunucumla eşleştir")
WARP = t("Use Cloudflare WARP", "Cloudflare WARP kullan")
OFF = t("Clear selections and connect all apps directly", "Seçimleri temizle ve tüm uygulamaları doğrudan bağla")
REPORT = t("Troubleshooting report", "Sorun giderme raporu")
QUIT = t("Quit (apps connect directly)", "Çık (uygulamalar doğrudan bağlanır)")


def desktop_palette(app):
    """Qt 6 without a matching platform theme (notably Plasma 5) defaults to light."""
    desktop = os.environ.get("XDG_CURRENT_DESKTOP", "").split(":")
    dark = app.palette().window().color().lightness() < 128
    if "KDE" in desktop:
        config = Path(os.getenv("XDG_CONFIG_HOME") or Path.home() / ".config") / "kdeglobals"
        colors = QSettings(str(config), QSettings.Format.IniFormat)
        scheme = str(colors.value("General/ColorScheme", "")).lower()
        if "highcontrast" in scheme or "high-contrast" in scheme:
            app.setProperty("highContrast", True)
        background = colors.value("Colors:Window/BackgroundNormal")
        if isinstance(background, list) and len(background) == 3:
            try:
                dark = QColor(*map(int, background)).lightness() < 128
            except (ValueError, OverflowError):
                pass
    elif "GNOME" in desktop:
        settings = QProcess()
        settings.start("/usr/bin/gsettings", ["get", "org.gnome.desktop.a11y.interface", "high-contrast"])
        if settings.waitForFinished(500) and bytes(settings.readAllStandardOutput()).strip() == b"true":
            app.setProperty("highContrast", True)
        else:
            settings.kill()
        settings.start("/usr/bin/gsettings", ["get", "org.gnome.desktop.interface", "color-scheme"])
        if settings.waitForFinished(500):
            dark = b"prefer-dark" in bytes(settings.readAllStandardOutput())
        else:
            settings.kill()
    if not dark or app.palette().window().color().lightness() < 128:
        return
    app.setStyle("Fusion")
    palette = app.palette()
    role = QPalette.ColorRole
    for roles, color in [
        ([role.Window, role.Button], "#2a2e32"),
        ([role.Base, role.ToolTipBase], "#1b1e20"),
        ([role.WindowText, role.Text, role.ButtonText, role.ToolTipText, role.HighlightedText], "#eff0f1"),
        ([role.PlaceholderText], "#aeb4ba"),
        ([role.Highlight], "#21699a"),
    ]:
        for item in roles:
            palette.setColor(item, QColor(color))
    for item in (role.WindowText, role.Text, role.ButtonText):
        palette.setColor(QPalette.ColorGroup.Disabled, item, QColor("#a0a6ac"))
    app.setPalette(palette)


def catalog():
    """Read visible desktop entries as data only. Never launch an Exec line."""
    roots = [os.getenv("XDG_DATA_HOME") or str(Path.home() / ".local/share"),
             *os.getenv("XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":"),
             "/var/lib/snapd/desktop", "/var/lib/flatpak/exports/share",
             str(Path.home() / ".local/share/flatpak/exports/share")]
    entries = {}
    seen = set()
    for root in dict.fromkeys(roots):
        for path in Path(root, "applications").glob("*.desktop"):
            if path.name in seen:
                continue
            seen.add(path.name)
            data = configparser.ConfigParser(interpolation=None, strict=False)
            try:
                data.read(path, encoding="utf-8")
                entry = data["Desktop Entry"]
                if entry.getboolean("Hidden", False) or entry.getboolean("NoDisplay", False):
                    continue
                name = entry.get(t("Name", "Name[tr]"), entry["Name"])
                icon = entry.get("Icon", "")
                command = shlex.split(entry.get("Exec", ""))
                keys = [path.stem, entry.get("X-Flatpak"), entry.get("X-SnapInstanceName"),
                        entry.get("StartupWMClass"), path.stem.split("_")[0]]
                if command:
                    keys.append(Path(command[0]).name)
                    keys.append(Path(command[0]).resolve().name)
                for key in filter(None, keys):
                    entries.setdefault(key.casefold(), (name, icon))
            except (KeyError, OSError, RuntimeError, ValueError, configparser.Error):
                continue
    return entries


ROLE = Qt.ItemDataRole
ASSETS = Path(__file__).parent
# The installed launcher uses python -I. Import only our adjacent, root-owned modules.
sys.path.insert(0, str(ASSETS))
from shortcuts import Shortcut, CONFIG

KDE = "KDE" in os.getenv("XDG_CURRENT_DESKTOP", "").split(":")
ROW = 52


def theme():
    app = QApplication.instance()
    palette = app.palette()
    bg = palette.window().color()
    hints = app.styleHints()
    # Support older Qt versions as well as desktops with custom contrast themes.
    accessibility = getattr(hints, "accessibility", lambda: None)()
    contrast = getattr(accessibility, "contrastPreference", lambda: None)()
    high = (app.property("highContrast") or getattr(contrast, "name", "") == "HighContrast"
            or "highcontrast" in (os.getenv("GTK_THEME", "") + app.style().objectName()).lower()
            or bg.name() in ("#000000", "#ffffff") and palette.windowText().color().name()
            in ("#ffffff", "#000000"))
    if high:
        # GNOME may expose high contrast through gsettings only. In that case
        # Qt's ordinary blue selection is too light to carry white text.
        if app.property("highContrast") and bg.name() not in ("#000000", "#ffffff"):
            fg, base = ("#ffffff", "#000000") if bg.lightness() < 128 else ("#000000", "#ffffff")
            return dict(high=True, bg=base, panel=base, text=fg, muted=fg, line=fg,
                        accent=fg, ink=base, hover=base, track=fg, button=fg)
        return dict(high=True, bg=bg.name(), panel=palette.base().color().name(),
                    text=palette.text().color().name(), muted=palette.windowText().color().name(),
                    line=palette.text().color().name(), accent=palette.highlight().color().name(),
                    ink=palette.highlightedText().color().name(), hover=palette.base().color().name(),
                    track=palette.text().color().name(), button=palette.windowText().color().name())
    if bg.lightness() < 128:
        return dict(high=False, bg="#131521", panel="#1e2232", text="#f4f5ff", muted="#b5bdd2",
                    line="#383e55", accent="#a6adff", ink="#171a32", hover="#2b314a",
                    track="#969eb5", button="#b7c1ff")
    return dict(high=False, bg="#f5f6fc", panel="#ffffff", text="#161c36", muted="#545f7c",
                line="#dce0ef", accent="#454cd8", ink="#ffffff", hover="#edf0ff",
                track="#707a94", button="#3741c2")


def glyph(name, color):
    """Small line icons drawn on the same 20-unit grid as the switch."""
    pm = QPixmap(40, 40)
    pm.setDevicePixelRatio(2)
    pm.fill(Qt.GlobalColor.transparent)
    p = QPainter(pm)
    p.setRenderHint(QPainter.RenderHint.Antialiasing)
    p.setPen(QPen(QColor(color), 1.65, Qt.PenStyle.SolidLine, Qt.PenCapStyle.RoundCap))
    if name == "search":
        p.drawEllipse(QRectF(2.5, 2.5, 11.5, 11.5))
        p.drawLine(13, 13, 17, 17)
    elif name == "details":
        for x, y in [(4, 11), (10, 4), (16, 8)]:
            p.drawLine(x, y, x, 16)
    elif name == "advanced":
        for y, x in [(6, 7), (14, 13)]:
            p.drawLine(2, y, x - 2, y)
            p.drawEllipse(QPointF(x, y), 2.3, 2.3)
            p.drawLine(x + 2, y, 18, y)
    else:
        p.drawRoundedRect(QRectF(2, 3, 16, 14), 3, 3)
        p.drawLine(2, 8, 18, 8)
    p.end()
    return QIcon(pm)


class Banner(QWidget):
    def __init__(self):
        super().__init__()
        self.sky = QSvgRenderer(str(ASSETS / "tunnel.svg"))
        self.setFixedHeight(104)
        layout = QVBoxLayout(self)
        layout.setContentsMargins(22, 3, 16, 3)
        layout.setSpacing(2)
        self.title = QLabel()
        self.title.setObjectName("connection")
        self.caption = QLabel()
        self.caption.setObjectName("provider")
        self.caption.setWordWrap(True)
        layout.addStretch()
        layout.addWidget(self.title)
        layout.addWidget(self.caption)
        layout.addStretch()
        self.message(t("Checking…", "Denetleniyor…"), "Sideroute", "waiting")

    def message(self, title, caption, health):
        if (self.title.text(), self.caption.text(), getattr(self, "health", None)) == (title, caption, health):
            return
        self.health = health
        self.title.setText(title)
        self.caption.setText(caption)
        self.caption.setContentsMargins(18, 0, 0, 0)
        self.update()

    def paintEvent(self, event):
        c = theme()
        p = QPainter(self)
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        shape = QPainterPath()
        shape.addRoundedRect(QRectF(self.rect()), 14, 14)
        if c["high"]:
            p.fillPath(shape, QColor(c["accent"]))
            dot = c["ink"]
        else:
            p.setClipPath(shape)
            self.sky.render(p, QRectF(self.rect()))
            dot = {"connected": "#79ffcf", "waiting": "#ffffff", "down": "#a8dbff"}.get(
                self.health, "#ffda8a")
        p.setBrush(QColor(dot))
        p.setPen(Qt.PenStyle.NoPen)
        p.drawEllipse(QPointF(27, self.caption.geometry().center().y() + 1), 4.5, 4.5)


class SwitchDelegate(QStyledItemDelegate):
    """Keep real list items with accessible check states. Only their paint changes."""
    def sizeHint(self, option, index):
        return QSize(160, ROW)

    def paint(self, p, option, index):
        p.save()
        c = self.parent().colors
        rect = option.rect
        state = QStyle.StateFlag
        focused = option.state & state.State_HasFocus
        hover = option.state & state.State_MouseOver
        on = bool(index.data(ROLE.CheckStateRole))
        p.fillRect(rect, QColor(c["hover" if hover or focused else "panel"]))
        if index.row():
            p.setPen(QColor(c["line"]))
            p.drawLine(rect.left() + 54, rect.top(), rect.right() - 12, rect.top())
        p.setRenderHint(QPainter.RenderHint.Antialiasing)
        if focused:
            p.setPen(QPen(QColor(c["accent"]), 2))
            p.drawRoundedRect(QRectF(rect.adjusted(2, 2, -2, -2)), 7, 7)
        icon = index.data(ROLE.DecorationRole)
        if not icon or icon.isNull():
            icon = self.parent().fallback
        icon.paint(p, rect.left() + 14, rect.top() + 12, 28, 28)
        p.setPen(QColor(c["text"]))
        label = rect.adjusted(54, 0, -68, 0)
        text = option.fontMetrics.elidedText(index.data(), Qt.TextElideMode.ElideMiddle, label.width())
        p.drawText(label, Qt.AlignmentFlag.AlignVCenter, text)
        x, y = rect.right() - 51, rect.top() + 15
        p.setPen(Qt.PenStyle.NoPen)
        p.setBrush(QColor(c["accent" if on else "track"]))
        p.drawRoundedRect(QRectF(x, y, 38, 22), 11, 11)
        p.setBrush(QColor(c["ink" if on else "panel"]))
        p.drawEllipse(QRectF(x + (19 if on else 3), y + 3, 16, 16))
        p.restore()


class Programs(QListWidget):
    def __init__(self, title):
        super().__init__()
        self.colors = theme()
        self.setAccessibleName(title)
        self.setItemDelegate(SwitchDelegate(self))
        self.setHorizontalScrollBarPolicy(Qt.ScrollBarPolicy.ScrollBarAlwaysOff)
        self.setUniformItemSizes(True)
        self.setMouseTracking(True)
        self.setCursor(Qt.CursorShape.PointingHandCursor)
        self.setMinimumHeight(ROW)
        self.setFrameShape(QFrame.Shape.NoFrame)
        self.setVerticalScrollMode(self.ScrollMode.ScrollPerPixel)

    def keyPressEvent(self, event):
        if event.key() in (Qt.Key.Key_Return, Qt.Key.Key_Enter, Qt.Key.Key_Space):
            if self.currentItem() and not self.currentItem().isHidden() and not event.isAutoRepeat():
                self.itemClicked.emit(self.currentItem())
        else:
            super().keyPressEvent(event)

    def sync(self, rows, active):
        def key(item):
            return item.data(ROLE.UserRole)[1] if item else None

        current = key(self.currentItem())
        old = self.currentRow()
        scroll = self.verticalScrollBar()
        pos = scroll.value()
        top = self.itemAt(2, 0)
        anchor = key(top)
        offset = self.visualItemRect(top).top() if top else 0
        self.setUpdatesEnabled(False)
        # Retain the actual item for unchanged apps, including its accessible identity.
        items = {key(self.item(i)): self.item(i) for i in range(self.count())}
        for i, (name, picture, app_id) in enumerate(rows):
            item = items.get(app_id)
            if item is None:
                item = QListWidgetItem()
                item.setData(ROLE.UserRole, ["forget" if active else "select", app_id])
                item.setFlags(item.flags() & ~Qt.ItemFlag.ItemIsUserCheckable)
                item.setCheckState(Qt.CheckState.Checked if active else Qt.CheckState.Unchecked)
                self.insertItem(i, item)
            elif self.row(item) != i:
                self.insertItem(i, self.takeItem(self.row(item)))
            item.setText(name)
            item.setToolTip(name)
            item.setData(ROLE.AccessibleTextRole, name + " · " + (
                t("On", "Açık") if active else t("Off", "Kapalı")))
            item.setIcon(picture)
        while self.count() > len(rows):
            self.takeItem(self.count() - 1)
        indices = {key(self.item(i)): i for i in range(self.count())}
        self.setCurrentRow(indices.get(current, min(old, self.count() - 1)))
        self.doItemsLayout()
        if pos and anchor in indices:
            item = self.item(indices[anchor])
            scroll.setValue(scroll.value() + self.visualItemRect(item).top() - offset)
        else:
            scroll.setValue(pos)
        self.setUpdatesEnabled(True)


def panel(layout):
    frame = QFrame()
    frame.setObjectName("panel")
    inner = QVBoxLayout(frame)
    inner.setContentsMargins(3, 3, 3, 3)
    inner.setSpacing(0)
    layout.addWidget(frame)
    return frame, inner


def section(text):
    label = QLabel(text)
    label.setObjectName("section")
    return label


class RouteText(QSyntaxHighlighter):
    """Emphasize the application lines in the unmodified CLI output."""
    def highlightBlock(self, line):
        if line and not line[0].isspace():
            fmt = QTextCharFormat()
            fmt.setForeground(QColor(theme()["button"]))
            fmt.setFontWeight(650)
            self.setFormat(0, len(line.encode("utf-16-le")) // 2, fmt)


class Desktop(QWidget):
    def __init__(self):
        super().__init__()
        self.setObjectName("desktop")
        self.setWindowTitle("Sideroute")
        self.resize(552, min(640, self.screen().availableGeometry().height() - 54))
        self.setMinimumWidth(min(400, self.screen().availableGeometry().width() - 12))
        icon = QIcon(str(ASSETS / "sideroute.svg"))
        self.setWindowIcon(icon)
        self.tray = QSystemTrayIcon(icon, self)
        self.menu = QMenu(self)
        self.indicator = None
        self.tray.setContextMenu(self.menu)
        self.tray.activated.connect(self.activate_tray)
        self.busy = False
        self.state = {}
        layout = QVBoxLayout(self)
        self.body = layout
        layout.setContentsMargins(24, 17, 24, 16)
        layout.setSpacing(10)
        self.header = QWidget()
        header = QHBoxLayout(self.header)
        header.setContentsMargins(0, 0, 0, 0)
        self.heading = header
        logo = QLabel()
        logo.setPixmap(icon.pixmap(QSize(34, 34), 2.0))
        header.addWidget(logo)
        title = QLabel("Sideroute")
        title.setObjectName("title")
        header.addWidget(title, 1)
        self.details_button = QPushButton(DETAILS)
        self.details_button.clicked.connect(self.details)
        header.addWidget(self.details_button)
        layout.addWidget(self.header)

        self.banner = Banner()
        layout.addWidget(self.banner)
        self.setup = QPushButton(WARP)
        self.setup.setObjectName("primary")
        self.setup.clicked.connect(self.warp)
        self.setup.hide()
        layout.addWidget(self.setup)
        self.welcome = QLabel(t("Turn on a switch to use the VPN for just that app.",
                                 "VPN kullanmasını istediğin uygulamanın anahtarını aç."))
        self.welcome.setWordWrap(True)
        self.welcome.setObjectName("welcome")
        layout.addWidget(self.welcome)
        self.active_title = section(REMOVE)
        layout.addWidget(self.active_title)
        self.saved, inner = panel(layout)
        self.active = Programs(REMOVE)
        inner.addWidget(self.active)
        self.saved.hide()
        self.active_title.hide()
        self.available_title = section(ROUTE)
        layout.addWidget(self.available_title)
        self.running, inner = panel(layout)
        self.search = QLineEdit()
        self.search.setPlaceholderText(t("Find an app…", "Uygulama ara…"))
        self.search.setAccessibleName(self.search.placeholderText())
        self.search.setClearButtonEnabled(True)
        self.search.textChanged.connect(self.filter)
        self.find_icon = self.search.addAction(QIcon(), QLineEdit.ActionPosition.LeadingPosition)
        self.find_icon.triggered.connect(self.search.setFocus)
        inner.addWidget(self.search)
        self.available = Programs(ROUTE)
        inner.addWidget(self.available, 1)
        self.hint = QLabel()
        self.hint.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.hint.setWordWrap(True)
        self.hint.setMinimumHeight(ROW)
        self.hint.hide()
        inner.addWidget(self.hint)
        layout.setStretchFactor(self.running, 1)
        footer = QHBoxLayout()
        self.footer = footer
        self.compact = False
        self.more = QPushButton(ADVANCED)
        self.more.setObjectName("options")
        self.options = QMenu(self.more)
        self.more.setMenu(self.options)
        footer.addWidget(self.more)
        footer.addStretch()
        self.shortcut = QLabel()
        self.shortcut.setObjectName("keys")
        self.shortcut.hide()
        footer.addWidget(self.shortcut)
        layout.addLayout(footer)
        for view in (self.available, self.active):
            view.itemClicked.connect(self.choose)
        self.actions = [(WARP, self.warp), (PAIR, self.pair), (REPORT, self.report),
                        (OFF, self.off), (QUIT, self.quit_direct)]
        self.tray_options = QMenu(ADVANCED, self.menu)
        for text, action in self.actions:
            self.tray_options.addAction(text, action)
        self.notice = QLabel()
        self.notice.setWordWrap(True)
        self.notice.setObjectName("welcome")
        self.notice.setVisible(False)
        layout.insertWidget(2, self.notice)
        self.keys = Shortcut(self, t, KDE)
        for text, action in self.actions:
            if text == OFF:
                self.options.addSeparator()
            self.options.addAction(text, action)
        QShortcut(QKeySequence.StandardKey.Find, self, activated=self.find)
        QShortcut(QKeySequence(Qt.Key.Key_Escape), self, activated=self.escape)
        self.restyle()
        self.fit_active()
        QApplication.instance().paletteChanged.connect(self.restyle)
        self.timer = QTimer(self)
        self.timer.timeout.connect(self.refresh)
        self.poll = QProcess(self)
        self.poll.finished.connect(self.receive)
        self.poll.errorOccurred.connect(lambda _: self.problem())
        self.task = QProcess(self)
        self.task.finished.connect(self.done)
        self.task.errorOccurred.connect(self.start_error)
        self.host = None
        self.menu.addAction(t("Open Sideroute", "Sideroute’u aç"), self.present)
        self.panel_watcher = QDBusServiceWatcher("org.kde.StatusNotifierWatcher", QDBusConnection.sessionBus(),
            QDBusServiceWatcher.WatchModeFlag.WatchForOwnerChange, self)
        self.panel_watcher.serviceOwnerChanged.connect(self.panel_changed)
        self.check_panel()
        self.timer.timeout.connect(self.check_panel)
        self.timer.timeout.connect(self.keys.sync)
        self.timer.start(4000)
        self.run(["resume"])

    def panel_changed(self, service, previous, owner):
        self.host = None
        QTimer.singleShot(250, self.check_panel)

    def check_panel(self):
        # A watcher may predate the actual panel and outlive it. Qt can keep
        # the old menu registered when a different watcher takes its name.
        bus = QDBusConnection.sessionBus()
        service = "org.kde.StatusNotifierWatcher"
        host = ""
        if bus.isConnected() and bus.interface().isServiceRegistered(service).value():
            msg = QDBusMessage.createMethodCall(service, "/StatusNotifierWatcher",
                                                "org.freedesktop.DBus.Properties", "Get")
            msg.setArguments([service, "IsStatusNotifierHostRegistered"])
            result = bus.call(msg, timeout=600)
            if result.arguments() and result.arguments()[0] is True:
                host = bus.interface().serviceOwner(service).value()
        elif QSystemTrayIcon.isSystemTrayAvailable():
            host = "legacy"
        if self.host != host:
            self.tray.hide()
            self.host = host
            if host:
                if host != "legacy" and not self.indicator:
                    try:
                        from indicator import Indicator
                        self.indicator = Indicator(self.menu)
                        self.indicator.update(self.tray.icon(), self.banner.title.text())
                    except ImportError:
                        pass
                if self.indicator and host != "legacy":
                    self.indicator.register()
                else:
                    self.tray.show()
                self.notice.hide()
                self.refresh()
            else:
                QTimer.singleShot(15000, self.tray_hint)

    def tray_hint(self):
        marker = CONFIG / "tray-notice"
        if self.host or marker.exists() or self.notice.isVisible():
            return
        self.notice.setText(t("This desktop has no tray. Open Sideroute from Applications to choose apps.",
                              "Bu masaüstünde sistem tepsisi yok. Uygulama seçmek için Sideroute’u Uygulamalar’dan aç."))
        self.notice.show()
        self.present()
        try:
            CONFIG.mkdir(parents=True, exist_ok=True)
            marker.touch()
        except OSError:
            pass

    def restyle(self):
        c = theme()
        for view in (self.active, self.available):
            view.colors = c
            view.fallback = glyph("app", c["muted"])
        self.more.setIcon(glyph("advanced", c["muted"]))
        self.details_button.setIcon(glyph("details", c["button"]))
        self.find_icon.setIcon(glyph("search", c["muted"]))
        banner_ink = c["ink"] if c["high"] else "#ffffff"
        self.setStyleSheet("""
            QWidget#desktop, QDialog {background: %(bg)s}
            QWidget {color: %(text)s; font-size: 14px}
            QLabel {background: transparent}
            QRadioButton {spacing: 8px; padding: 4px 0}
            QRadioButton::indicator {width: 14px; height: 14px; border: 2px solid %(track)s;
                                      border-radius: 9px; background: %(panel)s}
            QRadioButton::indicator:checked {width: 8px; height: 8px; border: 5px solid %(accent)s;
                                             background: %(ink)s}
            QRadioButton:focus {color: %(button)s; text-decoration: underline}
            QLabel#title {font-size: 21px; font-weight: 650}
            QLabel#connection {color: %(banner)s; font-size: 25px; font-weight: 650}
            QLabel#provider {color: %(banner)s; font-size: 14px; font-weight: 500}
            QLabel#section {font-size: 15px; font-weight: 650; padding-top: 6px}
            QLabel#keys {font-size: 12px; color: %(muted)s; padding: 4px 7px;
                         border: 1px solid %(line)s; border-radius: 5px}
            QLabel#welcome {padding-top: 8px}
            QFrame#panel, QPlainTextEdit, QLineEdit {background: %(panel)s;
                border: 1px solid %(line)s; border-radius: 12px}
            QPlainTextEdit {padding: 12px; font-size: 13px}
            QListWidget {border: none; background: %(panel)s; outline: none}
            QScrollBar:vertical {background: transparent; width: 10px; margin: 4px 2px}
            QScrollBar::handle:vertical {background: %(track)s; border-radius: 3px; min-height: 20px}
            QScrollBar::add-line:vertical, QScrollBar::sub-line:vertical {height: 0px}
            QScrollBar::add-page:vertical, QScrollBar::sub-page:vertical {background: transparent}
            QLineEdit {padding: 8px 10px; selection-background-color: %(accent)s;
                selection-color: %(ink)s}
            QFrame#panel QLineEdit {padding: 8px 10px; border-color: transparent;
                border-radius: 8px; border-bottom: 1px solid %(line)s}
            QFrame#panel QLineEdit:focus, QLineEdit:focus, QPlainTextEdit:focus {
                border: 2px solid %(accent)s; padding: 7px 9px}
            QPushButton {padding: 7px 12px; border-radius: 8px; border: 1px solid %(line)s;
                background: %(panel)s; color: %(button)s; font-weight: 600}
            QPushButton#options {background: transparent; color: %(muted)s;
                padding-left: 3px; padding-right: 18px; border-color: transparent}
            QPushButton#options:hover, QPushButton:hover {background: %(hover)s}
            QPushButton#primary, QPushButton:pressed {background: %(accent)s; color: %(ink)s}
            QPushButton#options:focus {border: 2px solid %(accent)s; padding: 6px 17px 6px 2px}
            QPushButton:focus {border: 2px solid %(accent)s; padding: 6px 11px}
            QPushButton#primary:focus {border-color: %(text)s}
            QPushButton#primary:disabled {background: %(hover)s; color: %(muted)s}
            QMenu {background: %(panel)s; border: 1px solid %(line)s; padding: 5px}
            QMenu::item {padding: 7px 22px; border-radius: 5px}
            QMenu::item:selected {color: %(ink)s; background: %(accent)s}
            QMenu::item:disabled {color: %(muted)s}
            QMenu::separator {height: 1px; background: %(line)s; margin: 5px}
        """ % dict(c, banner=banner_ink))
        self.placeholder(self.search)

    @staticmethod
    def placeholder(field):
        # Qt 6.4 has no placeholder-text-color stylesheet property.
        field.ensurePolished()
        pal = field.palette()
        pal.setColor(QPalette.ColorRole.PlaceholderText, QColor(theme()["muted"]))
        field.setPalette(pal)

    def escape(self):
        if self.search.text():
            self.search.clear()
        else:
            self.close()

    def find(self):
        self.search.setFocus()
        self.search.selectAll()

    def problem(self):
        self.render(dict(health="unknown", warp=False, active={}, available={}))

    def activate_tray(self, reason):
        if reason == QSystemTrayIcon.ActivationReason.Trigger:
            # AppIndicator opens the exported D-Bus menu itself. Hosts that
            # send Activate instead need us to show the same menu locally.
            self.menu.popup(QCursor.pos())

    @pyqtSlot()
    def present(self):
        self.showNormal()
        self.fit_screen()
        self.raise_()
        self.activateWindow()
        self.keys.sync()
        if self.keys.error:
            self.notice.setText(self.keys.error)
            self.notice.show()
            self.keys.error = ""
        self.refresh()

    @pyqtSlot()
    def stop(self):
        # Uninstall can arrive while a menu is open. Let the compositor
        # unmap the popup before its parent surface disappears. Mutter 46
        # can crash in meta_wayland_xdg_popup_unmap on abrupt disconnect.
        popup = QApplication.activePopupWidget()
        if popup is not None:
            popup.close()
            QApplication.sync()
        QApplication.exit(0)

    def closeEvent(self, event):
        self.hide()
        event.ignore()

    def refresh(self):
        if not self.isVisible() and not self.host:
            return
        if not self.busy and self.poll.state() == QProcess.ProcessState.NotRunning:
            self.poll.start(CLI, ["desktop-state"])

    def receive(self, code, _):
        data = bytes(self.poll.readAllStandardOutput())
        if self.busy:
            return
        try:
            self.render(json.loads(data))
        except (ValueError, KeyError):
            self.problem()

    def render(self, state):
        provider = "Cloudflare WARP" if state["warp"] else t("My server", "Sunucum")
        health = state["health"]
        title, caption = {
            "unknown": (t("Service unavailable", "Hizmet kullanılamıyor"),
                        t("Run setup again.", "Kurulumu tekrarla.")),
            "broken": (t("Routing problem", "Bağlantı sorunu"),
                       t("Some apps may connect directly.", "Bazı uygulamalar VPN’i atlayabilir.")),
            "unpaired": (t("Set up a connection", "Bağlantı kur"),
                         t("Choose WARP or your own server.", "WARP veya kendi sunucunu seç.")),
            "down": (t("Ready", "Hazır"), provider),
            "waiting": (t("Connecting…", "Bağlanıyor…"), provider),
            "connected": (t("Connected", "Bağlı"), provider),
            "stale": (t("No response", "Yanıt yok"), t("Check your connection.", "Bağlantını kontrol et.")),
        }[health]
        self.setup.setVisible(health == "unpaired")
        self.banner.message(title, caption, health)
        status = title + " · " + caption
        self.tray.setToolTip("Sideroute · " + status)
        if state == self.state or self.menu.isVisible():
            return
        self.state = state
        icon = ("warn" if health in ("unknown", "broken", "stale") else
                "on" if health == "connected" and state["active"] else "off")
        self.tray.setIcon(QIcon(str(ASSETS / f"tray-{icon}.svg")))
        self.menu.clear()
        self.menu.addAction(t("Open Sideroute", "Sideroute’u aç"), self.present)
        self.menu.addAction(status).setEnabled(False)
        self.menu.addSeparator()
        self.entries = catalog()
        shown = 0
        total = 0
        limit = max(4, min(12, (self.screen().availableGeometry().height() - 260) // 36))
        for active, view in [(True, self.active), (False, self.available)]:
            apps = state["active" if active else "available"]
            if active:
                self.active_title.setVisible(bool(apps))
                if not apps and self.active.hasFocus():
                    self.search.setFocus()
                self.saved.setVisible(bool(apps))
                self.welcome.setVisible(not apps and health != "unpaired")
                heading = ROUTE if apps else t("Running apps", "Çalışan uygulamalar")
                self.available_title.setText(heading)
                self.available.setAccessibleName(heading)
            rows = self.rows(apps, active)
            total += len(rows)
            if rows and shown < limit and health not in ("unknown", "unpaired"):
                self.menu.addAction(REMOVE if active else self.available_title.text()).setEnabled(False)
                for name, picture, app_id in rows[:limit - shown]:
                    args = ["forget" if active else "select", app_id]
                    short = self.fontMetrics().elidedText(" ".join(name.split()), Qt.TextElideMode.ElideMiddle, 300)
                    if picture.isNull():
                        picture = view.fallback
                    action = self.menu.addAction(picture, short.replace("&", "&&"))
                    action.setIconVisibleInMenu(True)
                    action.setToolTip(name)
                    action.setCheckable(True)
                    action.setChecked(active)
                    action.triggered.connect(lambda checked=False, a=args: self.tray_choose(a))
                    shown += 1
            view.sync(rows, active)
        self.fit_active()
        self.filter()
        # Only follow a user-initiated move. Background refreshes retain both
        # lists' anchors, even when a different program disappears above them.
        moved = getattr(self, "moved", None)
        if moved:
            view, app_id = moved
            self.moved = None
            for i in range(view.count()):
                item = view.item(i)
                if item.data(ROLE.UserRole)[1] == app_id and not item.isHidden():
                    view.setCurrentItem(item)
                    view.scrollToItem(item)
                    view.setFocus()
                    break
        if health == "unpaired":
            self.menu.addAction(t("Open setup…", "Kurulumu aç…"), self.present)
        elif health == "unknown":
            self.menu.addAction(REPORT, self.report)
        elif not total:
            self.menu.addAction(t("Open an app to see it here.", "Açtığın uygulamalar burada görünür.")).setEnabled(False)
        elif total > shown:
            self.menu.addAction(t("All apps…", "Tüm uygulamalar…"), self.find_from_tray)
        self.menu.addSeparator()
        self.menu.addMenu(self.tray_options)
        if self.indicator:
            self.indicator.update(self.tray.icon(), status)

    def tray_choose(self, args):
        # An exported checkable action can optimistically flip even if the
        # command fails. Rebuild from the daemon's answer in either case.
        self.state = {}
        self.run(args)

    def find_from_tray(self):
        self.present()
        self.find()

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.fit_active()

    def showEvent(self, event):
        super().showEvent(event)
        if not hasattr(self, "tracking"):
            self.tracking = self.windowHandle()
            self.tracking.screenChanged.connect(self.fit_screen)

    def fit_screen(self):
        self.fit_active()
        work = self.screen().availableGeometry()
        self.resize(min(self.width(), work.width() - 12), min(self.height(), work.height() - 42))

    def fit_active(self):
        available = self.screen().availableGeometry().height()
        short = available < 570 or self.height() < 512
        tiny = available < 440
        if self.compact != tiny:
            self.compact = tiny
            self.shortcut.setVisible(bool(self.shortcut.text()) and not tiny)
            (self.footer if tiny else self.heading).addWidget(self.details_button)
            self.header.setVisible(not tiny)
            self.details_button.show()
        self.banner.setFixedHeight(62 if tiny else 76 if short else 104)
        self.body.setSpacing(3 if tiny else 5 if short else 10)
        self.body.setContentsMargins(*((16, 6, 16, 6) if short else (24, 17, 24, 16)))
        count = min(3, max(1, (self.height() - 450) // ROW), self.active.count())
        self.active.setFixedHeight(max(count, 1) * ROW)

    def rows(self, apps, active):
        rows = []
        for key, (binary, pid) in apps.items():
            alias = key.partition(":")[2].split("/")[0]
            entry = (self.entries.get(alias.casefold()) or self.entries.get(binary.casefold())
                     or self.entries.get(binary.casefold().removesuffix("-bin")))
            if not entry and not active and not key.startswith(("image:", "appimage:")):
                continue
            fallback = binary if key.startswith(("image:", "appimage:")) else t("Other app", "Diğer uygulama")
            name, icon = entry or (fallback, "")
            rows.append((name, icon, key, pid))
        counts = Counter(row[0] for row in rows)
        seen = Counter()
        result = []
        for name, icon, key, pid in sorted(rows):
            if counts[name] > 1:
                seen[name] += 1
                name += " · " + str(seen[name])
            if not pid:
                name += t(" · next launch", " · sonraki açılışta")
            if not icon and pid and key.startswith(("image:", "appimage:")):
                try:
                    mount = next(p for p in Path(f"/proc/{pid}/exe").readlink().parents
                                 if p.name.startswith(".mount_"))
                    icon = str(mount / ".DirIcon")
                except (OSError, StopIteration):
                    pass
            picture = QIcon(icon) if icon.startswith("/") else QIcon.fromTheme(icon)
            result.append((name, picture, key))
        return result

    def filter(self):
        visible = False
        query = self.search.text().casefold().replace("i\u0307", "i")
        for i in range(self.available.count()):
            item = self.available.item(i)
            item.setHidden(query not in item.text().casefold().replace("i\u0307", "i"))
            visible |= not item.isHidden()
        self.hint.setText(t("No matches. Try another name.", "Sonuç yok. Başka bir ad dene.")
                          if query else t("Open an app to see it here.", "Açtığın uygulamalar burada görünür."))
        if not visible and self.available.hasFocus():
            self.search.setFocus()
        self.hint.setVisible(not visible)
        self.available.setVisible(visible)

    def choose(self, item):
        args = item.data(ROLE.UserRole)
        self.run(args)
        if args[0] == "select" and self.search.text():
            self.search.clear()
            self.available.setCurrentRow(0)
            self.available.scrollToTop()

    def off(self):
        self.run(["off"])

    def quit_direct(self):
        self.run(["pause"], after=self.stop)

    def dialog(self, name, width):
        dialog = QDialog(self)
        dialog.setWindowTitle(name + " · Sideroute")
        dialog.setAttribute(Qt.WidgetAttribute.WA_DeleteOnClose)
        dialog.resize(min(width, self.screen().availableGeometry().width() - 32),
                      min(510, self.screen().availableGeometry().height() - 60))
        layout = QVBoxLayout(dialog)
        layout.setContentsMargins(22, 18, 22, 18)
        layout.setSpacing(12)
        title = QLabel(name)
        title.setObjectName("title")
        layout.addWidget(title)
        return dialog, layout

    def reader(self, name):
        view = QPlainTextEdit()
        view.setAccessibleName(name)
        view.setFont(QFontDatabase.systemFont(QFontDatabase.SystemFont.FixedFont))
        view.setReadOnly(True)
        return view

    def details(self):
        dialog, layout = self.dialog(DETAILS, 730)
        subtitle = QLabel(t("Processes and live connections · routes based on your rules",
                            "Süreçler ve canlı bağlantılar · kurallarına göre bağlantı yolları"))
        subtitle.setWordWrap(True)
        layout.addWidget(subtitle)
        view = self.reader(subtitle.text())
        view.highlight = RouteText(view.document())
        layout.addWidget(view)
        footer = QHBoxLayout()
        options = QPushButton(ADVANCED)
        menu = QMenu(options)
        for text, action in self.actions[:3]:
            menu.addAction(text, action)
        options.setMenu(menu)
        footer.addWidget(options)
        footer.addStretch()
        close = QPushButton(t("Back to apps", "Uygulamalara dön"))
        close.clicked.connect(dialog.accept)
        footer.addWidget(close)
        layout.addLayout(footer)
        process = QProcess(dialog)

        def update():
            data = bytes(process.readAllStandardOutput()).decode(errors="replace").strip()
            if view.textCursor().hasSelection() or (data and view.toPlainText() == data):
                return
            scroll = view.verticalScrollBar()
            pos, cursor = scroll.value(), view.textCursor().position()
            view.setPlainText(data or t("No running apps.", "Çalışan uygulama yok."))
            text_cursor = view.textCursor()
            text_cursor.setPosition(min(cursor, view.document().characterCount() - 1))
            view.setTextCursor(text_cursor)
            scroll.setValue(pos)

        def refresh():
            if process.state() == QProcess.ProcessState.NotRunning:
                process.start(CLI, ["status", "--verbose"])

        process.finished.connect(update)
        timer = QTimer(dialog)
        timer.timeout.connect(refresh)

        def stop():
            # A QProcess may emit finished from its destructor. Disconnect
            # before Qt deletes the text view that the callback updates.
            timer.stop()
            process.finished.disconnect(update)
            if process.state() != QProcess.ProcessState.NotRunning:
                process.kill()
                process.waitForFinished(500)

        dialog.finished.connect(stop)
        timer.start(3000)
        refresh()
        dialog.open()

    def report(self):
        self.run(["report"], after=self.show_report)

    def show_report(self):
        dialog, layout = self.dialog(REPORT, 620)
        view = self.reader(REPORT)
        report = bytes(self.task.readAllStandardOutput()).decode(errors="replace")
        if t(False, True):
            for en, tr in {
                "Provider:": "Sağlayıcı:", "Tunnel:": "Tünel:", "server": "sunucu",
                "Tunneled processes": "Tüneldeki süreçler", "traffic:": "trafik:",
                "received": "alındı", "sent": "gönderildi", "policy:": "ilke:",
                "installed": "kurulu", "missing": "eksik", "unpaired": "eşleştirilmedi",
                "connected": "bağlı", "waiting": "bekleniyor", "down": "kapalı",
                "unknown": "bilinmiyor", "broken": "kesildi", "stale": "yanıt yok",
                "NSS resolve module configured": "NSS resolve modülü yapılandırılmış",
                "system lookups may bypass tunnel": "sistem sorguları tüneli atlayabilir",
                "Direct HTTPS": "Doğrudan HTTPS", "Tunnel HTTPS": "Tünel üzerinden HTTPS",
                "OK, IP masked": "Başarılı, IP gizli", "Same exit IP": "Çıkış IP’si aynı",
                "no answer": "yanıt yok", "true": "evet", "false": "hayır",
                "skipped (select an app first)": "atlandı (önce bir uygulama seç)",
            }.items():
                report = report.replace(en, tr)
        view.setPlainText(report)
        layout.addWidget(view)
        copy = QPushButton(t("Copy report", "Raporu kopyala"))
        copy.clicked.connect(lambda: QApplication.clipboard().setText(view.toPlainText()))
        layout.addWidget(copy)
        dialog.open()

    def pair(self):
        dialog, layout = self.dialog(PAIR, 460)
        instruction = t("Paste the pairing code from your server.",
                        "Sunucundaki eşleştirme kodunu yapıştır.")
        label = QLabel(instruction)
        label.setWordWrap(True)
        layout.addWidget(label)
        code = QLineEdit()
        code.setAccessibleName(instruction)
        code.setEchoMode(QLineEdit.EchoMode.Password)
        code.setPlaceholderText("sr1:…")
        self.placeholder(code)
        label.setBuddy(code)
        layout.addWidget(code)
        footer = QHBoxLayout()
        cancel = QPushButton(t("Cancel", "İptal"))
        cancel.clicked.connect(dialog.reject)
        pair = QPushButton(t("Pair", "Eşleştir"))
        pair.setObjectName("primary")
        pair.setDefault(True)
        pair.setEnabled(False)
        code.textChanged.connect(lambda s: pair.setEnabled(bool(s.strip())))

        def submit():
            secret = code.text().strip()
            if not secret.lower().startswith("sr1:"):
                label.setText(t("Use the whole code, starting with sr1:.", "sr1: ile başlayan kodun tamamını gir."))
                code.selectAll()
                code.setFocus()
                return
            code.clear()
            dialog.accept()
            self.run(["/usr/local/bin/sideroute-helper", "pair"], secret)

        pair.clicked.connect(submit)
        footer.addStretch()
        footer.addWidget(cancel)
        footer.addWidget(pair)
        layout.addLayout(footer)
        dialog.setMinimumWidth(min(440, self.screen().availableGeometry().width() - 32))
        dialog.adjustSize()
        dialog.open()

    def warp(self):
        self.run(["/usr/local/bin/sideroute-helper", "pair"], "warp")

    def run(self, args, secret=None, after=None):
        if self.busy:
            return
        self.busy = True
        self.after = after
        self.previous_focus = self.focusWidget()
        if args[0] in ("select", "forget") and self.previous_focus in (self.available, self.active):
            self.previous_focus = self.active if args[0] == "select" else self.available
            self.moved = (self.previous_focus, args[1])
        self.setEnabled(False)
        self.menu.setEnabled(False)
        self.banner.message(t("Connecting…", "Bağlanıyor…") if args[0] in ("select", "resume") or secret
                            else t("Working…", "İşlem sürüyor…"), "Sideroute", "waiting")
        self.task.start("/usr/bin/pkexec" if secret else CLI, args)
        if secret:
            self.task.write(secret.encode())
        self.task.closeWriteChannel()

    def start_error(self, err):
        if err == QProcess.ProcessError.FailedToStart:
            self.done(1, None)

    def done(self, code, _):
        self.busy = False
        self.setEnabled(True)
        self.menu.setEnabled(True)
        if self.previous_focus and self.previous_focus.isVisible():
            self.previous_focus.setFocus()
        err = bytes(self.task.readAllStandardError()).decode(errors="replace").strip()
        self.refresh()
        if code or err:
            self.moved = None
            box = QMessageBox(self)
            box.setWindowTitle(t("Sideroute warning", "Sideroute uyarısı"))
            box.setTextFormat(Qt.TextFormat.PlainText)
            box.setText(t("Action failed. Check your connection. For a troubleshooting report, open Advanced options.",
                          "İşlem başarısız oldu. Bağlantını kontrol et. Sorun giderme raporu için Gelişmiş seçenekler’i aç."))
            box.setDetailedText(err)
            box.exec()
        elif self.after:
            self.after()


def main():
    app = QApplication(sys.argv)
    app.setApplicationName("Sideroute")
    app.setDesktopFileName("sideroute")
    app.setQuitOnLastWindowClosed(False)
    bus = QDBusConnection.sessionBus()
    stopping = "--stop" in sys.argv
    if stopping or (bus.isConnected() and not bus.registerService(BUS)):
        if stopping or "--login" not in sys.argv:
            bus.call(QDBusMessage.createMethodCall(BUS, "/", "", "stop" if stopping else "present"))
        return
    desktop_palette(app)
    window = Desktop()
    bus.registerObject("/", window, QDBusConnection.RegisterOption.ExportAllSlots)
    if "--login" not in sys.argv:
        window.present()
    sys.exit(app.exec())


if __name__ == "__main__":
    main()
