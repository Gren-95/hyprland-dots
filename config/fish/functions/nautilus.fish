# nautilus from a terminal runs detached, so Ctrl+Z or closing the terminal
# cannot stop it. A stopped Nautilus keeps its D-Bus name, and every later
# Nautilus window (Super+E, "Show in folder" from other apps) then waits on it.
function nautilus --wraps nautilus --description 'Nautilus, detached from the terminal'
    if contains -- --help $argv; or contains -- -h $argv; or contains -- --version $argv
        command nautilus $argv
        return
    end
    command setsid -f nautilus $argv >/dev/null 2>&1
end
