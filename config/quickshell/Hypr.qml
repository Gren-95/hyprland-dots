pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland

// Since Hyprland 0.55 (Lua config), `hyprctl dispatch` takes a Lua
// dispatcher expression — old-style "dispatch exec foo" args error out.
Singleton {
    Process { id: dispatchProc; command: [] }
    // Run a raw Lua dispatcher expression, e.g. "hl.dsp.focus({ workspace = 3 })"
    function dispatch(luaExpr) {
        dispatchProc.command = ["hyprctl", "dispatch", luaExpr];
        dispatchProc.startDetached();
    }
    function focusWorkspace(id) {
        dispatch("hl.dsp.focus({ workspace = " + Number(id) + " })");
    }
    // Mouse wheel on the bar: the next or previous workspace with windows,
    // never wrapping around. Scrolling on past the last one opens the next
    // empty workspace (once: on an empty last workspace it stays put), and
    // scrolling back from the first one stays there.
    function scrollWorkspace(up) {
        const current = Hyprland.focusedWorkspace;
        const currentId = current ? current.id : 0;
        const ids = Hyprland.workspaces.values.map(w => w.id).filter(id => id > 0);
        if (up && !ids.some(id => id > currentId)) {
            const isEmpty = current && current.toplevels.values.length === 0;
            if (!isEmpty) dispatch('hl.dsp.focus({ workspace = "emptyn" })');
            return;
        }
        if (!up && !ids.some(id => id < currentId)) return;
        dispatch('hl.dsp.focus({ workspace = "' + (up ? "e+1" : "e-1") + '" })');
    }
}
