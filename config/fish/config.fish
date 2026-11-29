if status is-interactive

    # Quiet greeter.
    set fish_greeting ""

    # ===== Abbreviations =====
    # Expand inline on <space> so you see the real command before running it
    # (better for screen-sharing, screencasts, and muscle memory). Complex
    # chains live in functions/ where abbr expansion doesn't apply.

    # DNF
    abbr -a up   sudo dnf update
    abbr -a in   sudo dnf install
    abbr -a are  sudo dnf autoremove
    abbr -a re   sudo dnf remove
    abbr -a dls  sudo dnf list

    # Flatpak
    abbr -a fup  flatpak update
    abbr -a fin  flatpak install
    abbr -a fare flatpak remove --unused
    abbr -a fre  flatpak remove

    # Fisher
    abbr -a fishup fisher update

    # System
    abbr -a sdn shutdown now

    # System shortcuts
    abbr -a backup sudo timeshift --create
    abbr -a st     speedtest-cli --simple
    abbr -a rpgmd  xdg-open \$RPGMDECRYPT_PATH
    abbr -a vi  nvim
    abbr -a vim nvim
    abbr -a nano nvim
    abbr -a keys kb
    # ipa, mvup, kb, dots, music live in functions/ (multi-token pipes don't read well inline)

    # Random
    abbr -a nf  fastfetch
    abbr -a cls clear
    abbr -a tetris tetro-tui

    # ===== fzf =====
    # Colours from quickshell/Theme.qml. bg:-1 keeps the terminal's own
    # background so kitty's transparency still shows through. The behaviour
    # flags mirror what fzf.fish would otherwise set as its defaults - setting
    # this variable at all means the plugin stops supplying them.
    set -gx FZF_DEFAULT_OPTS "\
--cycle --layout=reverse --border --height=90% --preview-window=wrap --marker='*' \
--color=fg:#d6d3d1,fg+:#fafaf9,bg:-1,bg+:#332e2b \
--color=hl:#ff7a1a,hl+:#ffc531 \
--color=info:#78716c,prompt:#ff7a1a,pointer:#ff7a1a \
--color=marker:#2ee59d,spinner:#b57bff,header:#78716c \
--color=border:#3a3633,query:#fafaf9"

    # ===== Directory jumping =====
    # zoxide replaces the old `z` plugin. Guarded because this config syncs to
    # machines that may not have the binary installed yet.
    # The init script is cached and regenerated when the binary changes.
    if type -q zoxide
        set -l zbin (command -v zoxide)
        set -l zstamp "# zoxide $zbin "(path mtime $zbin)
        set -l zcache $HOME/.cache/fish/zoxide-init.fish
        if not test -f $zcache; or test (head -n1 $zcache) != "$zstamp"
            mkdir -p (path dirname $zcache)
            begin
                echo $zstamp
                zoxide init fish
            end >$zcache
        end
        source $zcache
    end

    # Reload (full restart, not just source — clears stale state).
    alias reload 'exec fish'

    # Claude Code without permission prompts (`command claude` for the prompted version).
    alias claude 'claude --dangerously-skip-permissions'

end

# Outside is-interactive: scripts + non-interactive shells (Claude Code,
# editor terminals) inherit these.
fish_add_path -g $BUN_INSTALL/bin $HOME/.local/bin $HOME/bin $HOME/.nix-profile/bin $HOME/.local/share/npm-global/bin
command -q sccache; and set -gx RUSTC_WRAPPER sccache
