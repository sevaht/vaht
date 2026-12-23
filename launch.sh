#!/usr/bin/env bash
# Runs the installed vaht (the Arch package, packaging/arch, or what
# packaging/install.sh put in /usr elsewhere) from a virtual terminal, with
# logging suited to a system in daily use. Edit the settings
# between runs; other arguments are passed on to vaht (for example
# --no-xwayland).
#
#   ./launch.sh            check the installed vaht is this checkout, then run it
#   ./launch.sh --build    build and install it first if it is not
#   ./launch.sh --debug    log what is needed to dig into a problem (--build
#                          and --debug may be given together)
#   ./launch.sh --debug-package
#                          with --build, also build and install the vaht-debug
#                          package, which makes the backtraces in the log name
#                          source lines (only the Arch package has it)
#   ./launch.sh --no-defaults
#                          with --build, install vaht alone: the vaht-defaults
#                          package (the programs vaht's default keys, menus and
#                          notifications use) is installed too unless this is
#                          given
#
# The check: the installed vaht was built from the commit checked out, with no
# changes since (`vaht --version` names its commit). If not, without --build
# it says how to build and install it, and waits for Enter before starting the
# installed one anyway; with --build it builds and installs the package
# (asking for your password to install) and then starts it. Where there is no
# makepkg (not Arch Linux), packaging/install.sh builds and installs instead.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

# Which events to record, as tracing filter directives, and whether they also
# go to journald (auto or off); the log file (~/.local/state/vaht/vaht.log)
# gets them either way.
#
# Normally: warnings, errors and the notable things (outputs, profiles,
# configuration reloads), in the log file and the journal. Cheap enough to
# leave on: a few lines a minute.
log_filter='info'
journald=auto
# With --debug: per-frame detail from the compositor and backend at trace,
# and per-window and per-action events at debug ("debug" alone also records
# NVIDIA's driver chatter, hundreds of lines a second). That is thousands of
# lines a second, which costs CPU and fills the log files in minutes, so
# it stays out of the journal.
debug_log_filter='info,vaht_compositor::compositor=trace,vaht_compositor::backend=trace,vaht_compositor::toplevels=debug,vaht_compositor::window_manager=debug,vaht_compositor::xwayland=debug'
debug_journald=off

installed=/usr/bin/vaht

# --build, --debug, --debug-package and --no-defaults are launch.sh's own; every other
# argument goes to vaht.
builds=no
debugs=no
debug_package=no
defaults=yes
vaht_arguments=()
for argument in "${@}"; do
    case ${argument} in
        --build) builds=yes ;;
        --debug) debugs=yes ;;
        --debug-package) debug_package=yes ;;
        --no-defaults) defaults=no ;;
        *) vaht_arguments+=("${argument}") ;;
    esac
done
if [[ ${debugs} == yes ]]; then
    log_filter=${debug_log_filter}
    journald=${debug_journald}
    echo "Logging for debugging: expect thousands of log lines a second."
fi

# Prints why the installed vaht is not this checkout, one reason a line;
# nothing if it is.
uninstalled_changes() {
    if [[ ! -x ${installed} ]]; then
        echo "vaht is not installed"
        return
    fi
    # `vaht --version` prints "vaht 0.1.0 (<commit>[-modified])".
    local version built
    # A library it was built against may have been updated since (a new
    # soname), so it cannot even start: that is a reason to rebuild, not an
    # error to show.
    if ! version=$("${installed}" --version 2>&1); then
        echo "the installed vaht does not run (${version#*: }); a library it needs changed, so it needs a rebuild"
        return
    fi
    built=$(sed -n 's/.*(\(.*\)).*/\1/p' <<<"${version}")
    local checkout
    checkout=$(git rev-parse --short=12 HEAD)
    if [[ -z ${built} || ${built} == unknown ]]; then
        echo "the installed vaht does not say which commit it was built from"
    elif [[ ${built} == *-modified ]]; then
        echo "the installed vaht was built from uncommitted changes (${built})"
    elif [[ ${built} != "${checkout}" ]]; then
        echo "the installed vaht is ${built}; the checkout is ${checkout}"
    fi
    if [[ -n $(git status --porcelain --untracked-files=no) ]]; then
        echo "the checkout has uncommitted changes"
    fi
}

# Builds the package from this checkout and installs it. A vaht installed
# before it was packaged (no package owns it) is removed first, since pacman
# will not install over files it does not own. Without makepkg, install.sh
# builds and installs it into /usr, over the last one; vaht-defaults is a
# package, so the programs it names are for that person to install.
build_and_install() {
    if ! command -v makepkg >/dev/null; then
        echo "No makepkg here: building and installing with packaging/install.sh..."
        sudo packaging/install.sh
        return
    fi
    if [[ -e ${installed} ]] && ! pacman -Qqo "${installed}" >/dev/null 2>&1; then
        echo "Removing the vaht installed without a package..."
        sudo packaging/install.sh --uninstall
    fi
    # --nocheck: the tests are ./checks's, run before each commit; run
    # again here they took most of the time an install took.
    local package_environment=()
    if [[ ${debug_package} == yes ]]; then
        package_environment=(VAHT_DEBUG_PACKAGE=1)
    fi
    (cd packaging/arch && env "${package_environment[@]}" makepkg -f --nocheck)
    # Every package built, but vaht-defaults when --no-defaults says not.
    local files=() file
    while IFS= read -r file; do
        if [[ ${defaults} == no && ${file##*/} == vaht-defaults-* ]]; then
            continue
        fi
        files+=("${file}")
    done < <(cd packaging/arch && env "${package_environment[@]}" makepkg --packagelist)
    sudo pacman -U "${files[@]}"
}

reasons=$(uninstalled_changes)
if [[ -n ${reasons} ]]; then
    echo "The installed vaht is not this checkout:"
    while IFS= read -r reason; do
        echo "  - ${reason}"
    done <<<"${reasons}"
    echo
    if [[ ${builds} == yes ]]; then
        build_and_install
    else
        echo "To build and install it (commit first, so it is named by its commit):"
        echo "  ./launch.sh --build"
        if command -v makepkg >/dev/null; then
            echo "or by hand: cd $(pwd)/packaging/arch && makepkg -fi --nocheck"
        else
            echo "or by hand: sudo $(pwd)/packaging/install.sh"
        fi
        echo
        if [[ -t 0 ]]; then
            read -r -p "Press Enter to start the installed vaht anyway, or Ctrl+C to stop. "
        fi
    fi
fi

exec "${installed}" \
    --journald "${journald}" \
    --log "${log_filter}" \
    "${vaht_arguments[@]}"
