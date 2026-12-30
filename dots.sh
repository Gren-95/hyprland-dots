#!/bin/bash
# dots.sh - Install, set up and manage the hyprland-dots dotfiles.
#
# Usage: dots.sh <command> [options]
#
# One-command install on a fresh machine:
#   bash <(curl -fsSL https://raw.githubusercontent.com/Gren-95/hyprland-dots/main/dots.sh) install
#
# Run `dots.sh --help` for the command list.

# Constants
DOTS_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Every CONFIG_ITEMS entry lives under config/, mirroring ~/.config.
CONFIG_SRC_DIR="$DOTS_DIR/config"
CONFIG_DIR="$HOME/.config"
LOG_FILE="$CONFIG_DIR/.dotfiles_symlink.log"
# Per user: the runtime dir is private, unlike a fixed name in the shared /tmp.
LOCK_FILE="${XDG_RUNTIME_DIR:-/tmp}/dots.lock"

# Config items to manage
CONFIG_ITEMS=(
    "hypr"
    "kitty"
    "quickshell"
    "scripts"
    "wayvnc"
    "fish"
    "ranger"
    "btop"
    "mpv"
    "fastfetch"
    "gtk-3.0"
    "gtk-4.0"
    "kdeglobals"
    "immich"
    "jellyfin"
)

# Options
# Session daemons run as systemd user units. COPIED, not symlinked:
# `systemctl disable` deletes a symlinked unit file, which would delete the repo
# copy. Enabled (not started): they start with the next graphical session, and
# restart.sh (Super+B) restarts them.
USER_UNITS=(
    "share/systemd/user/dots-sessiond.service"
)
# Installed (and kept in sync with the repo) by `dots.sh units`, but not
# enabled there: whether they run is the user's choice, made through
# dots-sessiond sync (the settings app's Sync panel) or setup.
INSTALL_ONLY_UNITS=(
    "share/systemd/user/jellyfin-sync.service"
    "share/systemd/user/jellyfin-sync.timer"
    "share/systemd/user/onedrive-sync.service"
    "share/systemd/user/onedrive-sync.timer"
)
# Units that no longer exist; `dots.sh units` stops, disables and removes them.
# The last three were the session daemon scripts that dots-sessiond replaced.
RETIRED_USER_UNITS=(
    "media-inhibit.service"
    "fullscreen-inhibit.service"
    "battery-notify.service"
    "power-auto.service"
    "bt-audio-recover.service"
)

USER_UNIT_DIR="$HOME/.config/systemd/user"

DRY_RUN=false
FORCE=false
VERBOSE=false
ASSUME_YES=false

# Colors (if terminal supports it)
if [[ -t 1 ]]; then
    RED='\033[0;31m'
    GREEN='\033[0;32m'
    YELLOW='\033[1;33m'
    BLUE='\033[0;34m'
    NC='\033[0m' # No Color
else
    RED=''
    GREEN=''
    YELLOW=''
    BLUE=''
    NC=''
fi

################################################################################
# Utility Functions
################################################################################

log_info() {
    echo -e "${BLUE}[INFO]${NC} $1"
}

log_success() {
    echo -e "${GREEN}[OK]${NC} $1"
}

log_warning() {
    echo -e "${YELLOW}[WARN]${NC} $1"
}

log_error() {
    echo -e "${RED}[ERROR]${NC} $1"
}

verbose() {
    if [[ "$VERBOSE" == true ]]; then
        echo -e "${BLUE}[VERBOSE]${NC} $1"
    fi
}

# One run at a time. flock holds the lock on an open descriptor: it is atomic,
# only this process owns it, and it goes away with the process however it
# ends, so there is no lock file to clean up (or to delete from under
# another run) and Ctrl-C simply stops the run.
acquire_lock() {
    exec 9>"$LOCK_FILE"
    if ! flock -n 9; then
        log_error "Another instance is running (lock held on $LOCK_FILE)"
        exit 1
    fi
    verbose "Lock acquired: $LOCK_FILE"
}

# Check if required tools are available
check_manager_tools() {
    local missing=()

    command -v jq >/dev/null 2>&1 || missing+=("jq")

    if [[ ${#missing[@]} -gt 0 ]]; then
        log_error "Missing required tools: ${missing[*]}"
        log_error "Please install them and try again"
        exit 1
    fi
}

# Verify dots directory exists
verify_dots_dir() {
    if [[ ! -d "$DOTS_DIR" ]]; then
        log_error "Dots directory not found: $DOTS_DIR"
        exit 1
    fi
}

# Check disk space (requires at least 100MB free)
check_disk_space() {
    local available
    available=$(df -BM "$CONFIG_DIR" | awk 'NR==2 {print $4}' | sed 's/M//')
    if [[ $available -lt 100 ]]; then
        log_error "Insufficient disk space. Available: ${available}MB, Required: 100MB"
        exit 1
    fi
    verbose "Disk space check: ${available}MB available"
}

# Get timestamp for backups
get_timestamp() {
    date +"%Y%m%d_%H%M%S"
}

# Get canonical path (resolve symlinks and relative paths)
get_canonical_path() {
    readlink -f "$1"
}

# Confirm action with user
confirm() {
    if [[ "$FORCE" == true ]]; then
        return 0
    fi

    echo -n "$1 [y/N]: "
    read -r response
    if [[ "$response" =~ ^[Yy]$ ]]; then
        return 0
    else
        return 1
    fi
}

################################################################################
# Log Management
################################################################################

# Initialize log file
init_log() {
    local timestamp
    timestamp=$(get_timestamp)
    cat >"$LOG_FILE" <<EOF
{
  "version": "1.0",
  "operations": [],
  "last_backup": "$timestamp"
}
EOF
    verbose "Log file initialized: $LOG_FILE"
}

# Add operation to log
log_operation() {
    local item="$1"
    local action="$2"
    local backup_path="$3"
    local timestamp
    timestamp=$(get_timestamp)

    if [[ "$DRY_RUN" == true ]]; then
        return
    fi

    # Create log if it doesn't exist
    if [[ ! -f "$LOG_FILE" ]]; then
        init_log
    fi

    # Add operation to log
    local temp_log
    temp_log=$(mktemp)
    jq --arg item "$item" \
        --arg action "$action" \
        --arg backup "$backup_path" \
        --arg time "$timestamp" \
        '.operations += [{
           "item": $item,
           "action": $action,
           "backup_path": $backup,
           "timestamp": $time
       }] | .last_backup = $time' "$LOG_FILE" >"$temp_log"

    mv "$temp_log" "$LOG_FILE"
    verbose "Logged operation: $action $item"
}

################################################################################
# Core Operations
################################################################################

# Check symlink status
check_symlink() {
    local item="$1"
    local target="$CONFIG_DIR/$item"
    local source="$CONFIG_SRC_DIR/$item"
    local canonical_source
    canonical_source=$(get_canonical_path "$source")

    if [[ ! -e "$target" && ! -L "$target" ]]; then
        echo "MISSING"
    elif [[ -L "$target" ]]; then
        local link_target
        link_target=$(readlink "$target")
        local canonical_link
        canonical_link=$(get_canonical_path "$target")

        if [[ ! -e "$target" ]]; then
            echo "BROKEN"
        elif [[ "$canonical_link" == "$canonical_source" ]]; then
            echo "OK"
        else
            echo "INCONSISTENT"
        fi
    elif [[ -d "$target" ]]; then
        echo "DIRECTORY"
    elif [[ -f "$target" ]]; then
        echo "FILE"
    else
        echo "UNKNOWN"
    fi
}

# Move an existing directory or file aside so a symlink can take its place.
backup_item() {
    local item="$1"
    local target="$CONFIG_DIR/$item"
    local timestamp
    timestamp=$(get_timestamp)
    local backup_name="${item}_bak_${timestamp}"
    local backup_path="$CONFIG_DIR/$backup_name"

    # Check if backup name already exists (shouldn't happen with timestamps)
    local counter=1
    while [[ -e "$backup_path" ]]; do
        backup_name="${item}_bak_${timestamp}_${counter}"
        backup_path="$CONFIG_DIR/$backup_name"
        ((counter++))
    done

    # Callers capture stdout as the backup path, so every log line goes to
    # stderr and stdout carries the path alone.
    if [[ "$DRY_RUN" == true ]]; then
        log_info "[DRY RUN] Would backup: $target -> $backup_path" >&2
        echo "$backup_path"
        return 0
    fi

    verbose "Backing up: $target -> $backup_path" >&2
    mv "$target" "$backup_path" || {
        log_error "Failed to backup $target" >&2
        return 1
    }

    log_success "Backed up: $item -> $backup_name" >&2
    echo "$backup_path"
}

# Create symlink
create_symlink() {
    local item="$1"
    local source="$CONFIG_SRC_DIR/$item"
    local target="$CONFIG_DIR/$item"

    if [[ ! -e "$source" ]]; then
        log_error "Source does not exist: $source"
        return 1
    fi

    if [[ "$DRY_RUN" == true ]]; then
        log_info "[DRY RUN] Would create symlink: $target -> $source"
        return 0
    fi

    verbose "Creating symlink: $target -> $source"
    ln -sf "$source" "$target" || {
        log_error "Failed to create symlink for $item"
        return 1
    }

    # Verify symlink
    local canonical_target
    canonical_target=$(get_canonical_path "$target")
    local canonical_source
    canonical_source=$(get_canonical_path "$source")

    if [[ "$canonical_target" != "$canonical_source" ]]; then
        log_error "Symlink verification failed for $item"
        return 1
    fi

    log_success "Symlinked: $item"
    return 0
}

# Remove symlink
remove_symlink() {
    local item="$1"
    local target="$CONFIG_DIR/$item"

    if [[ ! -L "$target" ]]; then
        verbose "Not a symlink, skipping: $target"
        return 0
    fi

    if [[ "$DRY_RUN" == true ]]; then
        log_info "[DRY RUN] Would remove symlink: $target"
        return 0
    fi

    verbose "Removing symlink: $target"
    rm "$target" || {
        log_error "Failed to remove symlink: $target"
        return 1
    }

    return 0
}

# Restore from backup
restore_backup() {
    local backup_path="$1"
    local item="$2"
    local target="$CONFIG_DIR/$item"

    if [[ ! -e "$backup_path" ]]; then
        log_warning "Backup not found: $backup_path"
        return 1
    fi

    if [[ "$DRY_RUN" == true ]]; then
        log_info "[DRY RUN] Would restore: $backup_path -> $target"
        return 0
    fi

    verbose "Restoring: $backup_path -> $target"
    mv "$backup_path" "$target" || {
        log_error "Failed to restore $backup_path"
        return 1
    }

    log_success "Restored: $item"
    return 0
}

################################################################################
# Commands
################################################################################

cmd_backup() {
    log_info "Starting backup and symlink operation..."

    # Pre-flight checks
    verify_dots_dir
    check_disk_space

    local symlinked=0
    local backed_up=0
    local skipped=0
    local failed=0

    for item in "${CONFIG_ITEMS[@]}"; do
        local source="$CONFIG_SRC_DIR/$item"
        local target="$CONFIG_DIR/$item"
        local status
        status=$(check_symlink "$item")

        verbose "Processing: $item (status: $status)"

        # Check if source exists
        if [[ ! -e "$source" ]]; then
            log_warning "Source not found, skipping: $source"
            ((skipped++))
            continue
        fi

        case "$status" in
            OK)
                log_info "Already correct: $item"
                ((skipped++))
                ;;

            INCONSISTENT | BROKEN)
                log_info "Fixing symlink: $item"
                remove_symlink "$item" || {
                    ((failed++))
                    continue
                }
                if create_symlink "$item"; then
                    log_operation "$item" "fixed" ""
                    ((symlinked++))
                else
                    ((failed++))
                fi
                ;;

            DIRECTORY | FILE)
                log_info "Backing up: $item"
                backup_path=$(backup_item "$item")
                if [[ $? -eq 0 ]]; then
                    if create_symlink "$item"; then
                        log_operation "$item" "backup_and_symlink" "$backup_path"
                        ((backed_up++))
                        ((symlinked++))
                    else
                        # Rollback: restore backup
                        if [[ "$DRY_RUN" == false ]]; then
                            log_warning "Symlink failed, rolling back..."
                            mv "$backup_path" "$target"
                        fi
                        ((failed++))
                    fi
                else
                    ((failed++))
                fi
                ;;

            MISSING)
                log_info "Creating symlink: $item"
                if create_symlink "$item"; then
                    log_operation "$item" "symlink" ""
                    ((symlinked++))
                else
                    ((failed++))
                fi
                ;;

            *)
                log_error "Unknown status for $item: $status"
                ((failed++))
                ;;
        esac
    done

    # Summary
    echo ""
    log_info "========== SUMMARY =========="
    echo "  Symlinked: $symlinked"
    echo "  Backed up: $backed_up"
    echo "  Skipped:   $skipped"
    echo "  Failed:    $failed"

    if [[ "$DRY_RUN" == false && -f "$LOG_FILE" ]]; then
        echo "  Log file:  $LOG_FILE"
    fi

    if [[ $failed -gt 0 ]]; then
        log_error "Some operations failed. Please review the errors above."
        exit 1
    fi

    log_success "Backup and symlink operation completed!"
}

cmd_undo() {
    log_info "Starting undo operation..."

    # Check if log file exists
    if [[ ! -f "$LOG_FILE" ]]; then
        log_error "No log file found. Nothing to undo."
        exit 1
    fi

    # Validate log file
    if ! jq empty "$LOG_FILE" 2>/dev/null; then
        log_error "Log file is corrupted or invalid JSON"
        exit 1
    fi

    # Get operations from log
    local operations
    operations=$(jq -r '.operations | length' "$LOG_FILE")

    if [[ $operations -eq 0 ]]; then
        log_info "No operations to undo."
        exit 0
    fi

    # Display what will be undone
    log_info "Found $operations operation(s) to undo:"
    jq -r '.operations[] | "  - \(.action) \(.item)"' "$LOG_FILE"
    echo ""

    if ! confirm "Proceed with undo?"; then
        log_info "Undo cancelled."
        exit 0
    fi

    local restored=0
    local removed=0
    local failed=0

    # Process operations in reverse order
    while IFS= read -r op; do
        local item
        item=$(echo "$op" | jq -r '.item')
        local action
        action=$(echo "$op" | jq -r '.action')
        local backup_path
        backup_path=$(echo "$op" | jq -r '.backup_path')

        verbose "Undoing: $action $item"

        # Leave the symlink in place when its backup is gone: removing it
        # would leave nothing at the target.
        local has_backup=false
        [[ -n "$backup_path" && "$backup_path" != "null" ]] && has_backup=true
        if [[ "$has_backup" == true && ! -e "$backup_path" ]]; then
            log_error "Backup not found, keeping the symlink: $backup_path"
            ((failed++))
            continue
        fi

        # Remove symlink if it exists
        if remove_symlink "$item"; then
            ((removed++))
        else
            ((failed++))
            continue
        fi

        # Restore backup if it exists
        if [[ "$has_backup" == true ]]; then
            if restore_backup "$backup_path" "$item"; then
                ((restored++))
            else
                ((failed++))
            fi
        fi
    done < <(jq -c '.operations | reverse | .[]' "$LOG_FILE")

    # Archive the log only after a clean undo, so a failed one can be retried.
    if [[ "$DRY_RUN" == false && $failed -eq 0 ]]; then
        local archive
        archive="${LOG_FILE}.$(get_timestamp)"
        mv "$LOG_FILE" "$archive"
        log_info "Log archived: $archive"
    fi

    # Summary
    echo ""
    log_info "========== SUMMARY =========="
    echo "  Symlinks removed: $removed"
    echo "  Backups restored: $restored"
    echo "  Failed:           $failed"

    if [[ $failed -gt 0 ]]; then
        log_error "Some operations failed. Please review the errors above."
        exit 1
    fi

    log_success "Undo operation completed!"
}

cmd_status() {
    log_info "Checking symlink status..."
    echo ""

    printf "%-15s %-15s %-50s\n" "ITEM" "STATUS" "DETAILS"
    printf "%-15s %-15s %-50s\n" "----" "------" "-------"

    local ok=0
    local issues=0

    for item in "${CONFIG_ITEMS[@]}"; do
        local status
        status=$(check_symlink "$item")
        local target="$CONFIG_DIR/$item"
        local details=""

        case "$status" in
            OK)
                details="${GREEN}Symlink OK${NC}"
                ((ok++))
                ;;
            INCONSISTENT)
                local link_target
                link_target=$(readlink "$target")
                details="${YELLOW}Points to: $link_target${NC}"
                ((issues++))
                ;;
            BROKEN)
                local link_target
                link_target=$(readlink "$target")
                details="${RED}Broken link to: $link_target${NC}"
                ((issues++))
                ;;
            MISSING)
                details="${YELLOW}Not found${NC}"
                ((issues++))
                ;;
            DIRECTORY)
                details="${YELLOW}Regular directory (not symlinked)${NC}"
                ((issues++))
                ;;
            FILE)
                details="${RED}Regular file (not symlinked)${NC}"
                ((issues++))
                ;;
            *)
                details="${RED}Unknown${NC}"
                ((issues++))
                ;;
        esac

        printf "%-15s %-15s %-50b\n" "$item" "$status" "$details"
    done

    echo ""
    log_info "========== SUMMARY =========="
    echo "  OK:     $ok"
    echo "  Issues: $issues"

    if [[ $issues -gt 0 ]]; then
        echo ""
        log_info "Suggestions:"
        echo "  - Run 'dots.sh fix' to fix inconsistent symlinks"
        echo "  - Run 'dots.sh backup' to create missing symlinks"
    fi
}

cmd_fix() {
    log_info "Fixing inconsistent symlinks..."

    verify_dots_dir

    local fixed=0
    local failed=0
    local skipped=0

    for item in "${CONFIG_ITEMS[@]}"; do
        local status
        status=$(check_symlink "$item")

        if [[ "$status" == "INCONSISTENT" || "$status" == "BROKEN" ]]; then
            log_info "Fixing: $item"

            if remove_symlink "$item" && create_symlink "$item"; then
                log_operation "$item" "fixed" ""
                ((fixed++))
            else
                ((failed++))
            fi
        else
            verbose "Skipping: $item (status: $status)"
            ((skipped++))
        fi
    done

    # Summary
    echo ""
    log_info "========== SUMMARY =========="
    echo "  Fixed:   $fixed"
    echo "  Skipped: $skipped"
    echo "  Failed:  $failed"

    if [[ $failed -gt 0 ]]; then
        log_error "Some operations failed. Please review the errors above."
        exit 1
    fi

    if [[ $fixed -eq 0 ]]; then
        log_success "No symlinks needed fixing!"
    else
        log_success "Fix operation completed!"
    fi
}

# Remove dangling ~/.config symlinks that point into the dots repo.
# Links become dangling when an item is dropped from CONFIG_ITEMS and its
# directory is deleted from the repo. Unrelated broken links are left alone.
cmd_prune() {
    local dots_physical
    dots_physical="$(readlink -f "$DOTS_DIR")"
    local removed=0 kept=0

    for link in "$CONFIG_DIR"/* "$CONFIG_DIR"/.*; do
        [[ -L "$link" ]] || continue
        [[ -e "$link" ]] && continue

        local target
        target="$(readlink "$link")"
        if [[ "$target" != "$DOTS_DIR"/* && "$target" != "$dots_physical"/* ]]; then
            verbose "Dangling but not ours, keeping: $link -> $target"
            kept=$((kept + 1))
            continue
        fi

        if [[ "$DRY_RUN" == true ]]; then
            log_info "[DRY RUN] Would remove dangling symlink: $link -> $target"
            removed=$((removed + 1))
            continue
        fi

        log_info "Removing dangling symlink: $link -> $target"
        rm "$link" || {
            log_error "Failed to remove: $link"
            continue
        }
        removed=$((removed + 1))
    done

    if [[ $removed -eq 0 ]]; then
        log_success "No dangling symlinks found!"
    else
        log_success "Prune completed: $removed dangling link(s) handled, $kept unrelated kept."
    fi
}

# Install the session daemon units into ~/.config/systemd/user and enable them.
# Nothing is started here, except dots-sessiond when this run removed the units
# it replaces, so that the battery warnings and the power profile do not wait
# for the next login.
cmd_units() {
    verify_dots_dir

    local item source unit took_over=false
    for item in "${USER_UNITS[@]}" "${INSTALL_ONLY_UNITS[@]}"; do
        source="$DOTS_DIR/$item"
        unit="$(basename "$item")"
        if [[ ! -f "$source" ]]; then
            log_error "Missing: $source"
            return 1
        fi
        if [[ "$DRY_RUN" == true ]]; then
            log_info "[DRY RUN] Would install $item -> $USER_UNIT_DIR/$unit and enable it"
            continue
        fi
        mkdir -p "$USER_UNIT_DIR"
        install -m 644 "$source" "$USER_UNIT_DIR/$unit" || {
            log_error "Failed to install $item"
            return 1
        }
        log_success "Installed: $USER_UNIT_DIR/$unit"
    done

    for unit in "${RETIRED_USER_UNITS[@]}"; do
        [[ -f "$USER_UNIT_DIR/$unit" ]] || continue
        if [[ "$DRY_RUN" == true ]]; then
            log_info "[DRY RUN] Would stop, disable and remove retired unit $unit"
            continue
        fi
        systemctl --user disable --now "$unit" >/dev/null 2>&1 || true
        rm -f "$USER_UNIT_DIR/$unit"
        log_success "Removed retired unit: $unit"
        case "$unit" in
            battery-notify.service | power-auto.service | bt-audio-recover.service) took_over=true ;;
        esac
    done

    [[ "$DRY_RUN" == true ]] && return 0

    systemctl --user daemon-reload || {
        log_error "systemctl --user daemon-reload failed"
        return 1
    }
    for item in "${USER_UNITS[@]}"; do
        unit="$(basename "$item")"
        systemctl --user enable "$unit" >/dev/null 2>&1 || {
            log_error "Failed to enable $unit"
            return 1
        }
        log_success "Enabled: $unit"
    done

    # dots-sessiond is also the config watcher now: the dotwatch.sh of an older
    # session would reload Hyprland a second time.
    if [[ "$took_over" == true && -x "$HOME/.local/bin/dots-sessiond" ]]; then
        pkill -f 'dotwatch\.sh|inotifywait -m -r -e close_write,moved_to,create' 2>/dev/null || true
        if systemctl --user restart dots-sessiond.service >/dev/null 2>&1; then
            log_success "Started dots-sessiond in place of the units it replaces"
        else
            log_warning "Could not start dots-sessiond now; it starts with the next graphical session"
        fi
    fi
    return 0
}

################################################################################
# Setup (dependencies, symlinks, units, one-time system configuration)
################################################################################

# Check if running on Fedora/Nobara
check_distro() {
    if [[ -f /etc/fedora-release ]] || [[ -f /etc/nobara-release ]]; then
        return 0
    else
        log_warning "This script is optimized for Fedora/Nobara"
        return 1
    fi
}

# Check if a command exists
command_exists() {
    command -v "$1" >/dev/null 2>&1
}

# ask <prompt> <Y|N>: yes/no question; <Y|N> is the default answer (Enter).
# Returns 0 for yes. With --yes every question is answered yes.
ask() {
    local prompt=$1 default=$2 reply=""
    if [[ "$ASSUME_YES" == true ]]; then
        echo "$prompt yes (--yes)"
        return 0
    fi
    read -p "$prompt " -n 1 -r reply || true
    echo
    if [[ "$default" == "Y" ]]; then
        [[ ! $reply =~ ^[Nn]$ ]]
    else
        [[ $reply =~ ^[Yy]$ ]]
    fi
}

# Check dependencies
check_setup_dependencies() {
    log_info "Checking dependencies..."

    local missing_deps=()
    mapfile -t missing_deps < <(deps_missing_required)

    if [[ ${#missing_deps[@]} -eq 0 ]]; then
        log_success "All dependencies are installed"
        return 0
    else
        log_warning "Missing dependencies: ${missing_deps[*]}"
        return 1
    fi
}

# Install dependencies (Fedora/Nobara)
install_dependencies() {
    if ! check_distro; then
        log_error "Automatic installation only supported on Fedora/Nobara"
        return 1
    fi

    log_info "Adding required COPR repositories..."
    if ! sudo dnf copr enable -y lionheartp/Hyprland; then
        log_error "Could not add the lionheartp/Hyprland COPR"
        return 1
    fi
    sudo dnf copr enable -y errornointernet/quickshell ||
        log_warning "Quickshell COPR not available — build from source: https://quickshell.outfoxxed.me"

    log_info "Installing dependencies..."
    if ! sudo dnf install -y "${DEPS_DNF[@]}"; then
        log_error "Could not install the dependencies (see the dnf output above)"
        return 1
    fi

    log_success "Dependencies installed"

    # ranger devicons plugin — provides file-type glyphs in the listing.
    local plug_dir="$CONFIG_DIR/ranger/plugins/ranger_devicons"
    if [[ ! -d "$plug_dir" ]]; then
        log_info "Installing ranger devicons plugin..."
        mkdir -p "$(dirname "$plug_dir")"
        git clone --depth 1 https://github.com/alexanderjeurissen/ranger_devicons "$plug_dir" >/dev/null 2>&1 &&
            log_success "ranger_devicons installed" ||
            log_warning "Failed to install ranger_devicons (network?)"
    fi
}

# Iosevka Nerd Font: the font of Hyprland, Quickshell, kitty and dots-lock, and
# the source of every icon glyph. Not packaged for Fedora, so it is fetched
# from the nerd-fonts release into the user font directory.
setup_font() {
    local dest="$HOME/.local/share/fonts/IosevkaNerdFont"
    local url="https://github.com/ryanoasis/nerd-fonts/releases/latest/download/Iosevka.tar.xz"

    if fc-list : family | grep -qi "Iosevka Nerd Font"; then
        log_success "Iosevka Nerd Font already installed"
        return 0
    fi

    log_info "Installing Iosevka Nerd Font..."
    mkdir -p "$dest"
    if curl -fsSL --retry 2 "$url" | tar -xJ -C "$dest" --wildcards '*.ttf'; then
        fc-cache -f "$dest" >/dev/null
        log_success "Iosevka Nerd Font installed to $dest"
    else
        log_warning "Font download failed (network?). Re-run: dots.sh setup"
    fi
}

# Create symlinks via the single-source dots.sh.
create_symlinks() {
    log_info "Creating symlinks via dots.sh..."
    bash "$DOTS_DIR/dots.sh" backup --force

    # Avatar symlink: point ~/.config/hypr/avatar.png to AccountsService icon.
    local avatar_link="$HOME/.config/hypr/avatar.png"
    local avatar_source
    avatar_source="/var/lib/AccountsService/icons/$(whoami)"
    ln -sf "$avatar_source" "$avatar_link"
    log_success "Avatar symlink -> $avatar_source"
}

# Check optional external dependencies
check_optional_deps() {
    local env_target="$HOME/.config/scripts/util.env"
    if [[ ! -f "$env_target" ]]; then
        log_warning "scripts/util.env not present — copy util.env.example to populate"
        log_warning "  cp $HOME/.config/scripts/util.env.example $env_target"
    fi
}

# The tools released as builds on GitHub: the media player, see setup_player, and
# immich-rs (https://github.com/Gren-95/immich-rs) for immich-sync.sh and
# jellyfin-music-rs (https://github.com/Gren-95/jellyfin-music-rs) for
# jellyfin-music-sync.sh. install_release_tool <name> [<file> <folder>]...
# installs a tool and further files of its release. It downloads the newest
# release's build for this machine, checks it against the release's
# SHA256SUMS and installs it to ~/.local/bin/<name>, where the scripts run
# it from; upi keeps it updated. A failed download or check leaves an
# installed copy as it was.
install_release_tool() {
    local name=$1 base asset tmp ok=false
    shift
    base="https://github.com/Gren-95/$name/releases/latest/download"
    asset="$name-$(uname -m)-linux.tar.gz"
    tmp=$(mktemp -d)
    log_info "Downloading $asset..."
    if curl -fsSL -o "$tmp/$asset" "$base/$asset" &&
        curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" &&
        (cd "$tmp" && sha256sum --check --ignore-missing --quiet SHA256SUMS) &&
        tar -xzf "$tmp/$asset" -C "$tmp" "$name" &&
        install -Dm755 "$tmp/$name" "$HOME/.local/bin/$name"; then
        ok=true
    fi
    while [[ $ok == true && $# -gt 0 ]]; do
        tar -xzf "$tmp/$asset" -C "$tmp" "$1" && install -Dm644 "$tmp/$1" "$2/$1" || ok=false
        shift 2
    done
    rm -rf "$tmp"
    if [[ $ok != true ]]; then
        log_error "Could not install $name from $base/$asset"
        return 1
    fi
    # The version is the last word: "3.4.2", or "jellyfin-music-rs 0.1.0".
    local version
    version=$("$HOME/.local/bin/$name" --version)
    log_success "$name ${version##* } installed"
}

# Install and configure the Immich sync: immich-rs, its login and schedule.
setup_immich_cli() {
    install_release_tool immich-rs || return 1

    # Wait for user to provide server URL and API key
    echo ""
    log_info "Configure Immich server connection"
    while true; do
        read -rp "  Server URL (e.g. https://immich.example.com): " immich_url
        [[ -n "$immich_url" ]] && break
        log_warning "URL cannot be empty"
    done
    while true; do
        read -rsp "  API key (Immich → Account Settings → API Keys): " immich_key
        echo
        [[ -n "$immich_key" ]] && break
        log_warning "API key cannot be empty"
    done

    "$HOME/.local/bin/immich-rs" login "$immich_url/api" "$immich_key" &&
        log_success "Logged in to Immich" ||
        log_error "Login failed — check your URL and API key"

    # Prompt for sync interval and write it to the crontab via dots-sessiond sync.
    echo ""
    log_info "How often should Immich sync run?"
    echo "  1) Every 30 minutes"
    echo "  2) Every 1 hour"
    echo "  3) Every 2 hours"
    echo "  4) Every 6 hours"
    read -p "  Choose [1-4] (default: 2): " interval_choice
    echo

    local cron_expr="0 * * * *"
    case "$interval_choice" in
        1) cron_expr="*/30 * * * *" ;;
        2) cron_expr="0 * * * *" ;;
        3) cron_expr="0 */2 * * *" ;;
        4) cron_expr="0 */6 * * *" ;;
    esac

    "$HOME/.local/bin/dots-sessiond" sync schedule immich "$cron_expr"
    log_success "Immich cron schedule: $cron_expr"

    read -p "Enable Immich background sync now? (Y/n) " -n 1 -r
    echo
    if [[ ! $REPLY =~ ^[Nn]$ ]]; then
        "$HOME/.local/bin/dots-sessiond" sync enable immich
        log_success "Immich background sync enabled"
    fi
}

# Set up Jellyfin music sync
setup_jellyfin_sync() {
    install_release_tool jellyfin-music-rs || return 1

    # The timer that runs the sync once a day is installed with the other user
    # units (copies, kept in sync with share/systemd/user/ by `dots.sh units`).
    if bash "$DOTS_DIR/dots.sh" units; then
        log_success "Jellyfin sync timer installed (once daily, Persistent — catches up missed runs)"
    else
        log_warning "Could not install the Jellyfin units. Re-run: dots.sh units"
    fi

    # The login is checked against the server before it is saved (mode 0600).
    local conf="$HOME/.config/jellyfin/sync.conf"
    if [[ ! -f "$conf" ]]; then
        log_info "Configure Jellyfin server connection"
        while true; do
            read -rp "  Server URL (e.g. https://jellyfin.example.com): " jf_url
            [[ -n "$jf_url" ]] && break
            log_warning "URL cannot be empty"
        done
        while true; do
            read -rsp "  API key (Jellyfin → Dashboard → API Keys): " jf_key
            echo
            [[ -n "$jf_key" ]] && break
            log_warning "API key cannot be empty"
        done
        if ! "$HOME/.local/bin/jellyfin-music-rs" --config "$conf" login "$jf_url" "$jf_key"; then
            log_error "Login failed — check the URL and API key, and that the server is reachable"
            return 1
        fi
        log_success "Jellyfin login saved"
    else
        log_success "Jellyfin login already configured"
    fi

    read -p "Enable Jellyfin background sync now? (Y/n) " -n 1 -r
    echo
    if [[ ! $REPLY =~ ^[Nn]$ ]]; then
        "$HOME/.local/bin/dots-sessiond" sync enable jellyfin
        log_success "Jellyfin background sync enabled"
    fi
}

# Set up scripts permissions
setup_scripts() {
    log_info "Setting up script permissions..."

    if [[ -d "$DOTS_DIR/config/scripts" ]]; then
        chmod +x "$DOTS_DIR"/config/scripts/*.sh "$DOTS_DIR"/config/scripts/lib/*.sh
        log_success "Script permissions set"
    else
        log_warning "Scripts directory not found"
    fi
}

# Point git at the tracked hooks. .git/hooks is not version controlled, so the
# pre-commit check only exists for a clone that opts in.
setup_git_hooks() {
    if [[ ! -d "$DOTS_DIR/.git" ]]; then
        return 0
    fi

    log_info "Enabling the tracked git hooks..."
    chmod +x "$DOTS_DIR"/.githooks/*
    git -C "$DOTS_DIR" config core.hooksPath .githooks
    log_success "core.hooksPath set to .githooks"
}

# Nautilus thumbnailers live outside ~/.config, so the symlink manager skips
# them. Link each tracked entry into the user thumbnailer directory.
setup_thumbnailers() {
    local dest="$HOME/.local/share/thumbnailers"
    local entry

    log_info "Linking Nautilus thumbnailers..."
    mkdir -p "$dest"
    for entry in "$DOTS_DIR"/share/thumbnailers/*.thumbnailer; do
        ln -sf "$entry" "$dest/$(basename "$entry")"
    done
    log_success "Thumbnailers linked into $dest"
}

# Desktop entries that override the system ones (share/applications/), linked into
# ~/.local/share/applications, which the launcher and gio read first. The
# commands they run are linked into ~/.local/bin: Exec cannot expand $HOME.
setup_desktop_entries() {
    local dest="$HOME/.local/share/applications"
    local entry

    log_info "Linking desktop entries..."
    mkdir -p "$dest" "$HOME/.local/bin"
    for entry in "$DOTS_DIR"/share/applications/*.desktop; do
        ln -sf "$entry" "$dest/$(basename "$entry")"
    done
    ln -sf "$DOTS_DIR/config/scripts/teamviewer.sh" "$HOME/.local/bin/dots-teamviewer"
    log_success "Desktop entries linked into $dest"
}

# Dolphin: its toolbar laid out like Nautilus's header bar
# (share/kxmlgui5/dolphin/dolphinui.rc, linked; Dolphin's toolbar editor
# replaces the link with its own copy) and no tabs reopened from last time.
setup_dolphin() {
    local dest="$HOME/.local/share/kxmlgui5/dolphin"
    mkdir -p "$dest"
    ln -sfn "$DOTS_DIR/share/kxmlgui5/dolphin/dolphinui.rc" "$dest/dolphinui.rc"
    if command -v kwriteconfig6 >/dev/null 2>&1; then
        kwriteconfig6 --file dolphinrc --group General --key RememberOpenedTabs false
    fi
    log_success "Dolphin toolbar linked into $dest"
}

# TeamViewer is only used to reach other computers, so its daemon does not
# start at boot: the TeamViewer entry (dots-teamviewer) runs it while the app
# is open.
setup_teamviewer() {
    systemctl list-unit-files --no-legend teamviewerd.service 2>/dev/null | grep -q . || return 0
    log_info "Stopping teamviewerd from starting at boot (needs sudo)..."
    if sudo systemctl disable --now teamviewerd.service; then
        log_success "teamviewerd starts with the TeamViewer app only"
    else
        log_warning "Could not disable teamviewerd"
    fi
}

# Thumbnailer programs. The file manager's thumbnail sandbox only sees /usr,
# so the scripts the .thumbnailer files call are installed to /usr/local/bin
# with sudo. model-thumbnailer renders STL, GLB and OBJ models;
# appimage-thumbnailer shows the icon packed in an AppImage.
SANDBOX_THUMBNAILERS=(model-thumbnailer appimage-thumbnailer)
# Programs from earlier versions, removed on install.
RETIRED_THUMBNAILERS=(stl-thumbnailer)

setup_sandbox_thumbnailers() {
    local name ok=true

    log_info "Installing thumbnailer programs to /usr/local/bin (needs sudo)..."
    for name in "${SANDBOX_THUMBNAILERS[@]}"; do
        if sudo install -Dm755 "$DOTS_DIR/share/thumbnailers/$name" "/usr/local/bin/$name"; then
            log_success "Installed /usr/local/bin/$name"
        else
            log_warning "Could not install $name"
            ok=false
        fi
    done
    for name in "${RETIRED_THUMBNAILERS[@]}"; do
        [[ -e "/usr/local/bin/$name" ]] && sudo rm -f "/usr/local/bin/$name"
    done
    # Files that failed before the programs existed are retried after this.
    rm -f "$HOME"/.cache/thumbnails/fail/gnome-thumbnail-factory/*
    [[ $ok == true ]] || return 1
    log_success "Restart Nautilus (nautilus -q) to pick them up"
}

# Settings app (apps/settings, Rust): built with cargo and installed to
# ~/.local/bin/settings, with its desktop entry linked for the launcher.
setup_settings_app() {
    local app="$DOTS_DIR/apps/settings"
    log_info "Building the settings app (first build takes a few minutes)..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/settings" "$HOME/.local/bin/settings" || return 1
    mkdir -p "$HOME/.local/share/applications"
    ln -sfn "$app/dots-settings.desktop" "$HOME/.local/share/applications/dots-settings.desktop"
    log_success "Settings app installed: run settings, or settings -p <panel>"
}

# Screenshot editor (apps/annotate, Rust): built with cargo and installed to
# ~/.local/bin/dots-annotate, which the screenshot card's Edit opens. Its
# desktop entry offers it in "Open with" for pictures.
setup_annotate() {
    local app="$DOTS_DIR/apps/annotate"
    log_info "Building the screenshot editor..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/dots-annotate" "$HOME/.local/bin/dots-annotate" || return 1
    mkdir -p "$HOME/.local/share/applications"
    ln -sfn "$app/dots-annotate.desktop" "$HOME/.local/share/applications/dots-annotate.desktop"
    log_success "Screenshot editor installed: ~/.local/bin/dots-annotate"
}

# Media player (https://github.com/Gren-95/unreel): the newest release's
# build in ~/.local/bin/unreel, which config/scripts/music.sh runs. Its
# desktop entry offers it for videos and music; the settings app makes it the
# default.
setup_player() {
    install_release_tool unreel \
        unreel.desktop "$HOME/.local/share/applications" \
        unreel.svg "$HOME/.local/share/icons/hicolor/scalable/apps" \
        unreel.fish "$HOME/.local/share/fish/vendor_completions.d"
}

# Lock screen (apps/lockscreen, Rust): built with cargo and installed to
# ~/.local/bin/dots-lock, which config/scripts/lock-screen.sh runs. Required:
# without it nothing can lock the session (hyprlock is gone, no fallback).
# Also removes the patched hyprlock an older setup installed.
setup_lockscreen() {
    local app="$DOTS_DIR/apps/lockscreen"
    log_info "Building the lock screen..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/dots-lock" "$HOME/.local/bin/dots-lock" || return 1
    if [[ -e /usr/local/bin/hyprlock ]]; then
        sudo rm -f /usr/local/bin/hyprlock || log_warning "Could not remove /usr/local/bin/hyprlock"
    fi
    log_success "Lock screen installed: ~/.local/bin/dots-lock"
}

# A per-user autostart entry that hides the package's own nm-applet entry
# (nm-applet stays installed for nm-connection-editor but must not run beside
# dots-net, which is the secret agent). The settings app's "Apps at login"
# panel edits this directory too, so an entry that is already there is not
# overwritten: one with Hidden=true is left as it is, any other is reported.
hide_nm_applet() {
    local entry="$HOME/.config/autostart/nm-applet.desktop"
    mkdir -p "$(dirname "$entry")" || return 1
    if [[ ! -e $entry ]]; then
        printf '[Desktop Entry]\nHidden=true\n' >"$entry" || return 1
    elif ! grep -qx 'Hidden=true' "$entry"; then
        log_warning "$entry exists without Hidden=true, so nm-applet can keep starting from it beside dots-net. Remove it or set Hidden=true, then re-run: dots.sh setup"
    fi
}

# Session daemon (apps/sessiond, Rust): built with cargo and installed to
# ~/.local/bin/dots-sessiond, which dots-sessiond.service runs and the settings
# app calls (power-once). It gives the battery warnings, switches the power
# profile, recovers Bluetooth audio and reloads Hyprland when its config is
# saved, so it is required.
setup_sessiond() {
    local app="$DOTS_DIR/apps/sessiond"
    log_info "Building the session daemon..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/dots-sessiond" "$HOME/.local/bin/dots-sessiond" || return 1
    log_success "Session daemon installed: ~/.local/bin/dots-sessiond"
    # A running daemon keeps the old build until it starts again.
    if systemctl --user -q is-active dots-sessiond.service 2>/dev/null; then
        if systemctl --user restart dots-sessiond.service; then
            log_success "dots-sessiond restarted with the new build"
        else
            log_warning "Could not restart dots-sessiond; restart it to use the new build: systemctl --user restart dots-sessiond"
        fi
    fi
}

# Network (apps/network, Rust): built with cargo and installed to
# ~/.local/bin/dots-net, which Quickshell runs (NetworkService.qml). It is
# NetworkManager's secret agent too, so it is required: without it Wi-Fi
# networks that need a password cannot be joined.
setup_network() {
    local app="$DOTS_DIR/apps/network"
    log_info "Building the network client..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/dots-net" "$HOME/.local/bin/dots-net" || return 1
    hide_nm_applet || return 1
    log_success "Network client installed: ~/.local/bin/dots-net"
}

# dots-type (apps/type, Rust): built with cargo and installed to
# ~/.local/bin/dots-type. The clipboard popup's "type" button runs it.
setup_type() {
    local app="$DOTS_DIR/apps/type"
    log_info "Building dots-type..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/dots-type" "$HOME/.local/bin/dots-type" || return 1
    log_success "dots-type installed: ~/.local/bin/dots-type"
}

# upi (apps/upi): checks and updates every package source, `upi --help`.
setup_upi() {
    local app="$DOTS_DIR/apps/upi"
    log_info "Building upi..."
    cargo build --release --locked --manifest-path "$app/Cargo.toml" || return 1
    install -Dm755 "$app/target/release/upi" "$HOME/.local/bin/upi" || return 1
    log_success "upi installed: run upi, or upi --check"
}

# Gcode Viewer (https://github.com/Gren-95/gcode-viewer): builds from source,
# registers it as the default opener for .gcode and installs its thumbnailer
# (sudo, same /usr sandbox reason as above).
setup_gcode_viewer() {
    local src="$HOME/.local/src/gcode-viewer"

    log_info "Installing Gcode Viewer build dependencies..."
    if ! sudo dnf install -y rust cargo libxkbcommon-devel wayland-devel; then
        log_warning "Could not install the Rust toolchain; skipping Gcode Viewer"
        return 0
    fi

    if [[ -d "$src/.git" ]]; then
        git -C "$src" pull --ff-only
    else
        mkdir -p "$(dirname "$src")"
        git clone https://github.com/Gren-95/gcode-viewer "$src"
    fi

    if bash "$src/scripts/install.sh" --all; then
        log_success "Gcode Viewer installed as the .gcode opener and thumbnailer"
    else
        log_warning "Gcode Viewer install failed. Re-run: dots.sh setup"
    fi
}

# The session daemon unit (dots-sessiond.service), which replaces the
# battery-notify, power-auto and bt-audio-recover units. Installed and enabled;
# it starts with the next graphical session.
setup_user_units() {
    log_info "Installing the session daemon unit..."
    if bash "$DOTS_DIR/dots.sh" units; then
        log_success "Session daemon unit installed and enabled"
    else
        log_warning "Could not install the units (no systemd user session?). Re-run: dots.sh units"
    fi
}

# The IPU6 webcam on laptops with a Himax HM1092 IR sensor but no kernel
# driver for it (system/dkms/ipu-bridge-noir/README.md): ipu-bridge rebuilt
# without that sensor, through DKMS, so the RGB camera gets its device node.
# Applies after a restart. Skipped on machines without that sensor, and once
# the kernel has the hm1092 driver.
setup_webcam_ir_fix() {
    local src="$DOTS_DIR/system/dkms/ipu-bridge-noir" name=ipu-bridge-noir version
    [[ -e /sys/bus/i2c/devices/i2c-HIMX1092:00 ]] || return 0
    modinfo hm1092 >/dev/null 2>&1 && return 0
    version=$(sed -n 's/^PACKAGE_VERSION="\(.*\)"/\1/p' "$src/dkms.conf")
    log_info "Installing $name $version for the webcam (DKMS, needs sudo)..."
    if sudo dnf install -y dkms "kernel-devel-$(uname -r)" &&
        sudo install -d "/usr/src/$name-$version" &&
        sudo install -m644 "$src/dkms.conf" "$src/Makefile" "$src/ipu-bridge.c" "/usr/src/$name-$version/" &&
        sudo install -Dm644 "$src/$name.conf" "/etc/depmod.d/$name.conf" &&
        { sudo dkms status "$name/$version" | grep -q installed || sudo dkms install "$name/$version"; } &&
        sudo depmod -a; then
        log_success "$name installed; the webcam works after a restart"
    else
        log_warning "Could not install $name: see system/dkms/$name/README.md"
    fi
}

# Kernel settings the session needs (system/sysctl.d), installed to
# /etc/sysctl.d and applied now.
setup_sysctl() {
    local file
    for file in "$DOTS_DIR"/system/sysctl.d/*.conf; do
        log_info "Installing $(basename "$file") to /etc/sysctl.d (needs sudo)..."
        if sudo install -Dm644 "$file" "/etc/sysctl.d/$(basename "$file")" &&
            sudo sysctl -q -p "/etc/sysctl.d/$(basename "$file")"; then
            log_success "$(basename "$file") applied"
        else
            log_warning "Could not apply $(basename "$file")"
        fi
    done
}

# Boot-time kernel settings sysctl cannot set (system/tmpfiles.d), installed
# to /etc/tmpfiles.d and applied now.
setup_tmpfiles() {
    local file
    for file in "$DOTS_DIR"/system/tmpfiles.d/*.conf; do
        log_info "Installing $(basename "$file") to /etc/tmpfiles.d (needs sudo)..."
        if sudo install -Dm644 "$file" "/etc/tmpfiles.d/$(basename "$file")" &&
            sudo systemd-tmpfiles --create "/etc/tmpfiles.d/$(basename "$file")"; then
            log_success "$(basename "$file") applied"
        else
            log_warning "Could not apply $(basename "$file")"
        fi
    done
}

# The one-VPN dispatcher script an older setup installed to
# /etc/NetworkManager/dispatcher.d is gone: dots-net and the settings app turn
# the other VPNs off themselves when they switch one on.
remove_nm_dispatcher() {
    local installed=/etc/NetworkManager/dispatcher.d/90-dots-one-vpn
    [[ -e $installed ]] || return 0
    log_info "Removing the retired one-VPN dispatcher script $installed (needs sudo)..."
    if sudo rm -f "$installed"; then
        log_success "$installed removed"
    else
        log_warning "Could not remove $installed"
    fi
}

# System units (system/systemd), installed to /etc/systemd/system and enabled.
setup_systemd_units() {
    local file name
    for file in "$DOTS_DIR"/system/systemd/*.service; do
        name=$(basename "$file")
        log_info "Installing $name to /etc/systemd/system (needs sudo)..."
        if sudo install -Dm644 "$file" "/etc/systemd/system/$name" &&
            sudo systemctl daemon-reload &&
            sudo systemctl enable "$name" >/dev/null 2>&1; then
            log_success "$name enabled"
        else
            log_warning "Could not enable $name"
        fi
    done
}

# The GDM login screen takes the password only, so it unlocks the login
# keyring. authselect writes and locks that setting, so this selects the
# authselect profile custom/dots: local with its own dconf-db
# (system/authselect/dots), keeping the features in use. Skipped unless
# authselect uses local or custom/dots.
setup_gdm_login() {
    local dir=/etc/authselect/custom/dots
    local -a current
    command_exists authselect || return 0
    read -r -a current < <(authselect current --raw 2>/dev/null)
    [[ ${current[0]:-} == local || ${current[0]:-} == custom/dots ]] || return 0
    log_info "Selecting the authselect profile custom/dots (needs sudo)..."
    if { [[ -d $dir ]] || sudo authselect create-profile dots --base-on=local \
        --symlink-meta --symlink-nsswitch --symlink-pam --symlink=dconf-locks >/dev/null; } &&
        sudo install -m644 "$DOTS_DIR/system/authselect/dots/dconf-db" "$dir/dconf-db" &&
        sudo authselect select custom/dots "${current[@]:1}" >/dev/null &&
        sudo dconf update; then
        log_success "The login screen takes the password from its next start"
    else
        log_warning "Could not select the authselect profile custom/dots"
    fi
}

# Initial system setup
system_setup() {
    log_info "Running initial system setup..."

    # Set GTK dark theme
    if command_exists gsettings; then
        log_info "Setting GTK dark theme..."
        gsettings set org.gnome.desktop.interface color-scheme "prefer-dark"
        log_success "GTK theme configured"
    fi

    setup_webcam_ir_fix
    setup_sysctl
    setup_tmpfiles
    setup_systemd_units
    remove_nm_dispatcher
    setup_gdm_login
    setup_teamviewer

    # Allow current user to manage Tailscale without sudo
    if command_exists tailscale; then
        log_info "Setting Tailscale operator to $USER..."
        sudo tailscale set --operator="$USER"
        log_success "Tailscale operator set to $USER"
    fi
}

# Create expected user directories
create_dirs() {
    log_info "Creating user directories..."
    local dirs=(
        "$HOME/Pictures/Screenshots"
        "$HOME/Pictures/wallpapers"
        "$HOME/Videos/Recordings"
        "$HOME/Music"
    )
    for d in "${dirs[@]}"; do
        mkdir -p "$d"
        log_success "Directory: $d"
    done
}

# Display setup summary
show_summary() {
    echo ""
    echo "========================================"
    echo "  Dotfiles Setup Complete!"
    echo "========================================"
    echo ""
    echo "Next steps:"
    echo "1. Log out and log back into Hyprland"
    echo "2. Drop wallpapers into ~/Pictures/wallpapers"
    echo "3. Review keybindings in hypr/modules/keys.lua"
    echo "4. Customize colors and themes to your liking"
    echo ""
    echo "Useful commands:"
    echo "  - Super+B: Restart all services"
    echo "  - Super+Shift+N: Change wallpaper"
    echo "  - Super+R: Open app launcher"
    echo ""
    echo "  - immich-rs login <url>/api <key>: Configure the Immich sync"
    echo "For more info, see README.md"
    echo "========================================"
}

# Main installation flow
setup_avatar() {
    log_info "Generating initials avatar..."
    if ! command_exists python3; then
        log_warning "python3 not found, skipping avatar generation"
        return
    fi
    if ! python3 -c "from PIL import Image" 2>/dev/null; then
        log_warning "python3-pillow not found, skipping avatar generation"
        return
    fi

    bash "$CONFIG_DIR/scripts/generate-avatar.sh" &&
        log_success "Avatar installed to /var/lib/AccountsService/icons/$(whoami)" ||
        log_warning "Avatar generation failed"
}

# Run one setup step; a failure is reported and setup carries on. Each step is
# independent (a failed build must not cost the avatar, the units and the
# summary), and every step can be repeated by running setup again.
# Called in an `if`, so set -e does not stop the step at its first error.
setup_step() {
    local name=$1
    shift
    if ! "$@"; then
        log_warning "$name did not complete. Fix the error above and re-run: dots.sh setup"
        SETUP_FAILED+=("$name")
    fi
}

# Full first-time setup. Safe to re-run: symlinks, units, directories and
# permissions are re-applied idempotently. Credential-driven steps (Immich,
# Jellyfin) are skipped with --yes.
cmd_setup() {
    set -e
    SETUP_FAILED=()

    # Shared dependency list (also used by scripts/doctor.sh).
    source "$DOTS_DIR/config/scripts/lib/deps.sh"

    echo "========================================"
    echo "  Hyprland Dotfiles Setup"
    echo "========================================"
    echo ""

    # Check dependencies
    if ! check_setup_dependencies; then
        if ask "Install missing dependencies? (y/N)" N; then
            install_dependencies || {
                log_error "Failed to install dependencies"
                exit 1
            }
        else
            log_warning "Proceeding without installing dependencies"
        fi
    fi

    # Confirm before creating symlinks
    echo ""
    if ask "Create symlinks for config directories? (Y/n)" Y; then
        setup_step "Symlinks" create_symlinks
    fi

    # Check optional dependencies
    check_optional_deps

    # Create expected directories
    setup_step "Directories" create_dirs

    # Font used by every surface and icon
    setup_step "Font" setup_font

    # Set up scripts
    setup_step "Script permissions" setup_scripts

    # Enable the tracked git hooks
    setup_step "Git hooks" setup_git_hooks

    # Nautilus thumbnailers
    setup_step "Thumbnailers" setup_thumbnailers

    # Desktop entry overrides (kitty as a single instance)
    setup_step "Desktop entries" setup_desktop_entries
    setup_step "Dolphin" setup_dolphin

    # Thumbnailers that run a program need a root-owned copy of it
    echo ""
    if ask "Install the 3D model and AppImage thumbnailers for Nautilus (needs sudo)? (Y/n)" Y; then
        setup_step "Thumbnailer programs" setup_sandbox_thumbnailers
    fi

    # The session daemon (battery warnings, power profile, Bluetooth audio,
    # config reload): the settings app calls it too, so it is not optional.
    setup_step "Session daemon" setup_sessiond

    # The session daemon as a systemd user unit
    echo ""
    if ask "Install and enable the session daemon unit? (Y/n)" Y; then
        setup_step "User units" setup_user_units
    fi

    # Nothing else locks the session, so this one is not optional.
    setup_step "Lock screen" setup_lockscreen

    # The bar's Network flyout and Wi-Fi password prompt run on it.
    setup_step "Network" setup_network

    # The clipboard popup types an entry with it.
    setup_step "dots-type" setup_type

    # The music shortcuts play with it.
    setup_step "Media player" setup_player

    echo ""
    if ask "Build and install the settings app, upi and the screenshot editor (needs cargo)? (Y/n)" Y; then
        setup_step "Settings app" setup_settings_app
        setup_step "upi" setup_upi
        setup_step "Screenshot editor" setup_annotate
    fi

    # System setup
    echo ""
    if ask "Run initial system setup (GTK theme)? (Y/n)" Y; then
        setup_step "System setup" system_setup
    fi

    # Credential-driven steps need typed input, so --yes skips them.
    echo ""
    if [[ "$ASSUME_YES" == true ]]; then
        log_info "--yes: skipping Immich/Jellyfin and Gcode Viewer (credentials or a long build); run dots.sh setup interactively for those"
    else
        if ask "Install and configure the Immich sync (downloads immich-rs)? (y/N)" N; then
            setup_step "Immich CLI" setup_immich_cli
        fi

        echo ""
        if ask "Set up Jellyfin music sync (downloads jellyfin-music-rs)? (y/N)" N; then
            setup_step "Jellyfin sync" setup_jellyfin_sync
        fi

        echo ""
        if ask "Install Gcode Viewer as the .gcode opener and thumbnailer (builds from source, needs sudo)? (y/N)" N; then
            setup_step "Gcode Viewer" setup_gcode_viewer
        fi
    fi

    # Generate avatar
    echo ""
    if ask "Generate initials avatar for lockscreen? (Y/n)" Y; then
        setup_step "Avatar" setup_avatar
    fi

    # Show summary
    show_summary
    if ((${#SETUP_FAILED[@]} > 0)); then
        log_warning "Steps that did not complete: ${SETUP_FAILED[*]}"
        return 1
    fi
}

################################################################################
# Install (curl bootstrap: clone the repo, then run setup)
################################################################################

cmd_install() {
    local repo="https://github.com/Gren-95/hyprland-dots.git"
    local dest="$HOME/dotfiles"

    echo "========================================="
    echo "  hyprland-dots installer"
    echo "========================================="
    echo ""

    if ! command -v git >/dev/null 2>&1; then
        log_info "Installing git..."
        sudo dnf install -y git
    fi

    if [[ -d "$dest/.git" ]]; then
        log_info "Dotfiles already cloned, pulling latest..."
        git -C "$dest" pull
    else
        if [[ -d "$dest" ]]; then
            log_error "$dest already exists but is not a git repo. Remove it and try again."
            exit 1
        fi
        log_info "Cloning dotfiles to $dest..."
        git clone "$repo" "$dest"
    fi

    log_success "Repo ready at $dest"
    echo ""

    local args=(setup)
    [[ "$ASSUME_YES" == true ]] && args+=(--yes)
    exec bash "$dest/dots.sh" "${args[@]}"
}

################################################################################
# Main
################################################################################

show_usage() {
    cat <<EOF
Hyprland dotfiles installer, setup and symlink manager

Usage: $(basename "$0") <command> [options]

Commands:
  install   Clone the repo to ~/dotfiles and run setup (curl one-liner entry point)
  setup     Install dependencies, symlinks, units and one-time system config
  backup    Create backups and symlinks
  undo      Restore backups and remove symlinks
  status    Show current symlink status
  fix       Fix inconsistent symlink paths
  prune     Remove dangling ~/.config symlinks pointing into this repo
  units     Install the user units: enable the session daemons, keep the Jellyfin timer as toggled (no sudo)

Options:
  -y, --yes    Non-interactive setup: answer yes to every prompt. Steps that
               need credentials typed in (Immich, Jellyfin) are skipped.
  --dry-run    Preview changes without executing
  --force      Skip confirmation prompts
  --verbose    Show detailed output
  -h, --help   Show this help message

Examples:
  $(basename "$0") setup --yes         # Unattended first-time setup
  $(basename "$0") backup --dry-run    # Preview backup operation
  $(basename "$0") status              # Check symlink status
  $(basename "$0") fix                 # Fix inconsistent symlinks
  $(basename "$0") undo                # Undo last operation
  $(basename "$0") units               # Install session daemon user units

EOF
}

main() {
    local command=""

    while [[ $# -gt 0 ]]; do
        case "$1" in
            install | setup | backup | undo | status | fix | prune | units)
                command="$1"
                shift
                ;;
            -y | --yes)
                ASSUME_YES=true
                shift
                ;;
            --dry-run)
                DRY_RUN=true
                shift
                ;;
            --force)
                FORCE=true
                shift
                ;;
            --verbose)
                VERBOSE=true
                shift
                ;;
            -h | --help)
                show_usage
                exit 0
                ;;
            *)
                log_error "Unknown argument: $1"
                show_usage
                exit 1
                ;;
        esac
    done

    if [[ -z "$command" ]]; then
        log_error "No command specified"
        show_usage
        exit 1
    fi

    case "$command" in
        install)
            cmd_install
            return
            ;;
        setup)
            verify_dots_dir
            cmd_setup
            return
            ;;
    esac

    check_manager_tools
    verify_dots_dir

    # Acquire lock (except for status command)
    if [[ "$command" != "status" ]]; then
        acquire_lock
    fi

    case "$command" in
        backup) cmd_backup ;;
        undo) cmd_undo ;;
        status) cmd_status ;;
        fix) cmd_fix ;;
        prune) cmd_prune ;;
        units) cmd_units ;;
    esac
}

main "$@"
