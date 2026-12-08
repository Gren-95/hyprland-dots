// The bar's network: runs `dots-net serve` (apps/network) and speaks JSON
// lines with it. State comes in as full snapshots; commands go out through
// send(). dots-net is also NetworkManager's secret agent: its password
// requests are routed here to the row being joined in an open flyout
// (`joining`) or to the NetworkPrompt queue (`prompts`).
//
// One instance, netService, in shell.qml's root scope (see the singleton
// warning in DESIGN.md). A password is passed straight to send() and never
// kept in a property.
import QtQuick
import Quickshell
import Quickshell.Io

Scope {
    id: svc

    // The last snapshot from dots-net (protocol.rs `State`), null until the
    // first one and while dots-net is restarting.
    property var state: null
    // Set from shell.qml while game mode is on: dots-net stops reading
    // Tailscale until it is cleared.
    property bool paused: false
    // The SSID the user is joining from an open flyout: a password request for
    // it is answered in that row. Cleared when the flyout closes.
    property string joining: ""
    // The request answered in the flyout row ({ id, name, retry }), or null.
    property var inlineRequest: null
    // Requests for the top prompt, oldest first.
    property var prompts: []

    signal secretRequested(int id, string name, string kind, bool retry)
    signal toast(string text, string key)
    // A request that was shown ended without an answer (deadline, or
    // NetworkManager took it back). Sent before it is dropped, so the field
    // that shows it can still tell whether something was typed.
    signal secretGone(int id, string name)

    function goneText(name) { return "The password request for " + name + " ended: pick the network again"; }

    function send(obj) {
        if (!proc.running) return false;
        proc.write(JSON.stringify(obj) + "\n");
        return true;
    }

    // Answer a request with a password, or give it up (password null).
    function answer(request, password) {
        if (password === null) send({ cmd: "cancel", id: request.id });
        else send({ cmd: "secret", id: request.id, password: password });
        _drop(request.id);
    }

    function _drop(id) {
        if (inlineRequest && inlineRequest.id === id) inlineRequest = null;
        prompts = prompts.filter(r => r.id !== id);
    }

    // Giving up: the flyout closed, or another network is being joined.
    onJoiningChanged: if (inlineRequest && inlineRequest.name !== joining) answer(inlineRequest, null)
    onPausedChanged: send({ cmd: "pause", on: paused })

    onSecretRequested: (id, name, kind, retry) => {
        const request = { id: id, name: name, retry: retry };
        if (joining !== "" && name === joining) {
            if (inlineRequest) answer(inlineRequest, null);
            inlineRequest = request;
        } else {
            prompts = prompts.concat([request]);
        }
    }

    function _handle(line) {
        let event;
        try {
            event = JSON.parse(line);
        } catch (e) {
            console.warn("NetworkService: dots-net sent a line that is not JSON");
            return;
        }
        if (event.state) {
            svc.state = event.state;
        } else if (event.secret) {
            const s = event.secret;
            svc.secretRequested(s.id, s.name, s.kind, s.retry);
        } else if (event["secret-gone"]) {
            const id = event["secret-gone"].id;
            const request = svc.inlineRequest && svc.inlineRequest.id === id ? svc.inlineRequest
                : svc.prompts.find(r => r.id === id);
            if (!request) return;
            svc.secretGone(id, request.name);
            svc._drop(id);
        } else if (event.toast) {
            svc.toast(event.toast.text, event.toast.key ?? "");
        } else if (event.result && !event.result.ok) {
            // A failed command shows in state.error; a `secret`/`cancel` whose
            // request is over ("request expired") was already dropped above.
            console.warn("NetworkService: " + event.result.cmd + " failed: " + event.result.error);
        }
    }

    Process {
        id: proc
        command: [Paths.home + "/.local/bin/dots-net", "serve"]
        running: true
        stdinEnabled: true
        stdout: SplitParser { onRead: data => svc._handle(data) }
        stderr: SplitParser { onRead: data => console.warn(data) }
        onStarted: if (svc.paused) svc.send({ cmd: "pause", on: true })
        onRunningChanged: {
            if (running) return;
            // Its requests died with it; NetworkManager asks the next one again.
            svc.state = null;
            svc.inlineRequest = null;
            svc.prompts = [];
            restartTimer.restart();
        }
    }
    Timer {
        id: restartTimer
        interval: 2000
        onTriggered: proc.running = true
    }
}
