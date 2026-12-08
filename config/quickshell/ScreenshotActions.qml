// Post-capture action sheet: opens top-right next to the tray after a
// screenshot is saved (toast-like). Shows a thumbnail of the capture +
// 4 actions: Edit, OCR, Reveal, Done.
// Auto-dismisses on action invoke; Esc / click-outside closes.
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io

Scope {
    id: root
    property bool open: false
    property string path: ""

    function show(filePath) {
        path = filePath || "";
        if (!path) return;
        open = true;
    }
    function close() { open = false; }

    Process { id: actProc; command: [] }
    function runAction(cmd) {
        actProc.command = cmd;
        actProc.startDetached();
        close();
    }
    // The actions live here, not on the buttons: the buttons sit inside the
    // card's Loader component, out of reach of the key handler.
    function edit()   { runAction([Paths.home + "/.local/bin/dots-annotate", root.path]); }
    function ocr()    { runAction(["bash", Paths.scripts + "/screenshot-ocr.sh", root.path]); }
    function reveal() { runAction(["nautilus", root.path]); }

    PopupCard {
        open: root.open
        cardWidth: 480
        cardHeight: 360
        edge: "right"
        // Sit below the toast stack when toasts also live top-right.
        topOffset: settingsStore.toastPosition === "right" && notifService.activeList.length > 0
            ? Math.min(notifService.activeList.length, settingsStore.toastMax) * 120 : 0
        onClosed: root.close()
        onKeyPressed: (e) => {
            if (e.key === Qt.Key_Escape) { root.close(); e.accepted = true; }
            else if (e.key === Qt.Key_E) { root.edit(); e.accepted = true; }
            else if (e.key === Qt.Key_O) { root.ocr(); e.accepted = true; }
            else if (e.key === Qt.Key_R) { root.reveal(); e.accepted = true; }
            else if (e.key === Qt.Key_Return || e.key === Qt.Key_Enter) {
                root.edit(); e.accepted = true;
            }
        }
        contentComponent: Component {
            Item {
                ColumnLayout {
                    anchors {
                        top: parent.top
                        left: parent.left
                        right: parent.right
                        margins: Theme.spacing.lg
                    }
                    spacing: Theme.spacing.md

                    Text {
                        Layout.fillWidth: true
                        text: "Screenshot saved"
                        color: Theme.fg
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.md
                        font.bold: true
                        horizontalAlignment: Text.AlignHCenter
                    }

                    // Thumbnail preview.
                    Rectangle {
                        Layout.alignment: Qt.AlignHCenter
                        implicitWidth: 320
                        implicitHeight: 180
                        radius: 8 * Theme.radiusScale
                        color: Theme.bgDeep
                        border.color: Theme.borderSubtle
                        border.width: 1
                        clip: true
                        Image {
                            anchors.fill: parent
                            anchors.margins: 1
                            source: root.path ? "file://" + root.path : ""
                            fillMode: Image.PreserveAspectFit
                            asynchronous: true
                            cache: false
                            sourceSize.width: 640
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        text: root.path
                        color: Theme.mutedDeep
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.xs
                        elide: Text.ElideMiddle
                        horizontalAlignment: Text.AlignHCenter
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.topMargin: Theme.spacing.sm
                        spacing: Theme.spacing.sm
                        ActionBtn {
                            glyph: "󰏘"; label: "Edit"
                            accent: Theme.accent.blue
                            onActivated: root.edit()
                        }
                        ActionBtn {
                            glyph: "󰗋"; label: "OCR"
                            accent: Theme.accent.purple
                            onActivated: root.ocr()
                        }
                        ActionBtn {
                            glyph: "󰉋"; label: "Reveal"
                            accent: Theme.accent.yellow
                            onActivated: root.reveal()
                        }
                        ActionBtn {
                            glyph: "󰅖"; label: "Done"
                            accent: Theme.accent.green
                            onActivated: root.close()
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        Layout.topMargin: -4
                        text: "E edit · O ocr · R reveal · Esc done"
                        color: Theme.mutedDeep
                        font.family: Theme.font
                        font.pixelSize: Theme.fontSize.xs
                        horizontalAlignment: Text.AlignHCenter
                    }
                }
            }
        }
    }

    component ActionBtn: Rectangle {
        id: btn
        property string glyph: ""
        property string label: ""
        property color accent: Theme.accent.blue
        signal activated()
        function activate() { activated() }

        Layout.fillWidth: true
        implicitHeight: 60
        radius: 8 * Theme.radiusScale
        color: hover.containsMouse
            ? Theme.alpha(accent, 0.18)
            : Theme.bgDeep
        border.color: hover.containsMouse ? accent : Theme.borderSubtle
        border.width: 1
        Behavior on color { ColorAnimation { duration: Theme.duration.fast } }
        Behavior on border.color { ColorAnimation { duration: Theme.duration.fast } }

        ColumnLayout {
            anchors.centerIn: parent
            spacing: 2
            Text {
                Layout.alignment: Qt.AlignHCenter
                text: btn.glyph
                color: btn.accent
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.lg
            }
            Text {
                Layout.alignment: Qt.AlignHCenter
                text: btn.label
                color: hover.containsMouse ? Theme.fg : Theme.fgMuted
                font.family: Theme.font
                font.pixelSize: Theme.fontSize.xs
            }
        }

        MouseArea {
            id: hover
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: btn.activate()
        }
    }
}
