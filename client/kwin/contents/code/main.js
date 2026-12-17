// sideroute: sends the window's PID to the sideroute D-Bus service, which moves the whole app
// into the tunnel (or back) without restarting it. KWin's callDBus sends numbers as int32.
function toggle(window) {
    if (!window || !window.pid) return;
    callDBus("io.github.attaberuku.Sideroute", "/io/github/attaberuku/Sideroute",
             "io.github.attaberuku.Sideroute", "Toggle", window.pid);
}

const turkish = readConfig("Language", "").split("_")[0] === "tr";
registerUserActionsMenu(function (window) {
    return {
        text: turkish ? "Bu uygulama için Sideroute’u aç/kapat" : "Toggle Sideroute for this app",
        icon: "network-vpn",
        triggered: function () { toggle(window); }
    };
});

registerShortcut("SiderouteToggle",
                 turkish ? "Sideroute: Etkin uygulama için aç/kapat" :
                 "Sideroute: toggle for the active app",
                 "Meta+Alt+V", function () { toggle(workspace.activeWindow); });
