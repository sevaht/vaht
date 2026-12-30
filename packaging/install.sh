#!/usr/bin/env bash
# Installs vaht and the files it needs from the system: the executables (vaht,
# vaht-gui, its windows in one program (vaht-settings, the Global settings window;
# vaht-outputs, the window for outputs, their wallpapers and output profiles;
# vaht-bindings, the window for keys and mouse buttons;
# vaht-rules, the window for window rules;
# vaht-menus, the window for menus;
# and vaht-dialog, the run and command dialogs, are links to it, which is
# how it knows which to be), and vaht-audio, which cycles the default audio sink), the
# login-screen entry (wayland-sessions/vaht.desktop), the portal choice
# (xdg-desktop-portal/vaht-portals.conf) and the session target
# (systemd/user/vaht-session.target), which ties the portals to the session,
# and the screen-share portal's settings for vaht sessions
# (xdg-desktop-portal-wlr/vaht), which pick with vaht's own menu. Packages call it with --destdir;
# a user without root installs with --user.
#
#   packaging/install.sh                   build, then install into /usr (as root)
#   packaging/install.sh --prefix /usr/local
#   packaging/install.sh --user            build, then install for this user only
#   packaging/install.sh --destdir "$pkgdir" --no-build   (a package's install step)
#   packaging/install.sh --uninstall [--user | --prefix ...]
#
# What it installs, system-wide (PREFIX is /usr unless given):
#   PREFIX/bin/vaht
#   PREFIX/bin/vaht-gui
#   PREFIX/bin/{vaht-settings,vaht-outputs,vaht-bindings,vaht-rules,vaht-menus,vaht-dialog}   links to vaht-gui
#   PREFIX/bin/vaht-audio
#   PREFIX/share/applications/vaht-settings.desktop    the Global settings window, in launchers
#   PREFIX/share/applications/vaht-outputs.desktop     the Output settings window, in launchers
#   PREFIX/share/applications/vaht-bindings.desktop    the Bindings window, in launchers
#   PREFIX/share/applications/vaht-rules.desktop       the Window rules window, in launchers
#   PREFIX/share/applications/vaht-menus.desktop       the Menus window, in launchers
#   PREFIX/share/applications/vaht-run.desktop         the run dialog's icon (hidden)
#   PREFIX/share/applications/vaht-command.desktop     the command dialog's icon (hidden)
#   PREFIX/share/applications/vaht-title.desktop       the title dialog's icon (hidden)
#   PREFIX/share/wayland-sessions/vaht.desktop        display managers list it
#   PREFIX/share/xdg-desktop-portal/vaht-portals.conf  portals for XDG_CURRENT_DESKTOP=vaht
#   PREFIX/share/glib-2.0/schemas/50_vaht.gschema.override   dark colors by default in vaht
#   PREFIX/lib/systemd/user/vaht-session.target        the session, for the service manager
#   /etc/xdg/xdg-desktop-portal-wlr/vaht               screen share picks with vaht's menu
#   PREFIX/share/vaht/styles/default.toml                 the default style, to read and copy
#   PREFIX/share/vaht/options/palette/*.toml           color palettes for the default style
#   PREFIX/share/bash-completion/completions/{vaht,vaht-audio}   shell completions,
#   PREFIX/share/zsh/site-functions/{_vaht,_vaht-audio}          made by `vaht generate`
#   PREFIX/share/fish/vendor_completions.d/{vaht,vaht-audio}.fish
#   PREFIX/share/man/man1/vaht*.1                      man pages, one per command
#   PREFIX/share/doc/vaht/                             README and design notes
#   PREFIX/share/licenses/vaht/LICENSE
# and for one user (--user):
#   ~/.local/bin/vaht
#   ~/.local/bin/vaht-gui
#   ~/.local/bin/{vaht-settings,vaht-outputs,vaht-bindings,vaht-rules,vaht-menus,vaht-dialog}   links to vaht-gui
#   ~/.local/bin/vaht-audio
#   ~/.config/xdg-desktop-portal/vaht-portals.conf
#   ~/.config/systemd/user/vaht-session.target
#   ~/.config/xdg-desktop-portal-wlr/vaht
# (no dark default: GSettings takes a desktop's defaults only from the
# system's schemas, so choose Dark in the Global settings window; and
# no login-screen entry: display managers read only system directories;
# run vaht from a virtual terminal instead).
#
# vaht's configuration is not installed: without ~/.config/vaht, vaht uses
# its built-in files, and `vaht import fluxbox` converts a Fluxbox setup.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

prefix=/usr
destdir=
mode=system
build=yes
action=install

usage() {
    sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "${BASH_SOURCE[0]}"
}

while [[ ${#} -gt 0 ]]; do
    case ${1} in
        --prefix) prefix=${2:?--prefix needs a directory}; shift 2 ;;
        --destdir) destdir=${2:?--destdir needs a directory}; shift 2 ;;
        --user) mode=user; shift ;;
        --no-build) build=no; shift ;;
        --uninstall) action=uninstall; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "install.sh: unknown option ${1}" >&2; usage >&2; exit 2 ;;
    esac
done

if [[ ${mode} == user ]]; then
    bin_dir=${HOME}/.local/bin
    portal_dir=${XDG_CONFIG_HOME:-${HOME}/.config}/xdg-desktop-portal
    unit_dir=${XDG_CONFIG_HOME:-${HOME}/.config}/systemd/user
    share_dir=${XDG_CONFIG_HOME:-${HOME}/.config}/xdg-desktop-portal-wlr
    session_dir=
    application_dir=
    doc_dir=
    styles_dir=
    palettes_dir=
    license_dir=
    completions_dir=
    man_dir=
    schema_dir=
else
    bin_dir=${destdir}${prefix}/bin
    portal_dir=${destdir}${prefix}/share/xdg-desktop-portal
    unit_dir=${destdir}${prefix}/lib/systemd/user
    # The system's XDG configuration directory, whatever the prefix.
    share_dir=${destdir}/etc/xdg/xdg-desktop-portal-wlr
    session_dir=${destdir}${prefix}/share/wayland-sessions
    application_dir=${destdir}${prefix}/share/applications
    doc_dir=${destdir}${prefix}/share/doc/vaht
    styles_dir=${destdir}${prefix}/share/vaht/styles
    palettes_dir=${destdir}${prefix}/share/vaht/options/palette
    license_dir=${destdir}${prefix}/share/licenses/vaht
    completions_dir=${destdir}${prefix}/share
    man_dir=${destdir}${prefix}/share/man/man1
    schema_dir=${destdir}${prefix}/share/glib-2.0/schemas
fi

# Where cargo puts the programs it builds: CARGO_TARGET_DIR, as for cargo
# itself (the package keeps a directory of its own), else target.
built=${CARGO_TARGET_DIR:-target}/release

# Where `vaht generate` writes what it makes, before it is installed.
generated=${built}/generated

# The windows of vaht-gui: each is a link to it by the window's name.
windows=(vaht-settings vaht-outputs vaht-bindings vaht-rules vaht-menus vaht-dialog)

# Has GSettings read the schemas' defaults again. A package leaves it to the
# package manager, which does it once the files are in place.
compile_schemas() {
    if [[ -n ${schema_dir} && -z ${destdir} ]]; then
        glib-compile-schemas "${schema_dir}"
    fi
}

# Every file this installs, as "source destination mode".
files=(
    "${built}/vaht ${bin_dir}/vaht 755"
    "${built}/vaht-gui ${bin_dir}/vaht-gui 755"
    "${built}/vaht-audio ${bin_dir}/vaht-audio 755"
    "data/vaht-portals.conf ${portal_dir}/vaht-portals.conf 644"
    "data/vaht-session.target ${unit_dir}/vaht-session.target 644"
    "data/xdg-desktop-portal-wlr-vaht ${share_dir}/vaht 644"
)
if [[ -n ${session_dir} ]]; then
    files+=(
        "data/vaht.desktop ${session_dir}/vaht.desktop 644"
        "data/50_vaht.gschema.override ${schema_dir}/50_vaht.gschema.override 644"
        "data/styles/default.toml ${styles_dir}/default.toml 644"
        "data/options/palette/blue.toml ${palettes_dir}/blue.toml 644"
        "data/options/palette/bronze.toml ${palettes_dir}/bronze.toml 644"
        "data/options/palette/brown.toml ${palettes_dir}/brown.toml 644"
        "data/options/palette/crimson.toml ${palettes_dir}/crimson.toml 644"
        "data/options/palette/cyan.toml ${palettes_dir}/cyan.toml 644"
        "data/options/palette/green.toml ${palettes_dir}/green.toml 644"
        "data/options/palette/indigo.toml ${palettes_dir}/indigo.toml 644"
        "data/options/palette/orange.toml ${palettes_dir}/orange.toml 644"
        "data/options/palette/pink.toml ${palettes_dir}/pink.toml 644"
        "data/options/palette/purple.toml ${palettes_dir}/purple.toml 644"
        "data/options/palette/red.toml ${palettes_dir}/red.toml 644"
        "data/options/palette/slate.toml ${palettes_dir}/slate.toml 644"
        "data/options/palette/teal.toml ${palettes_dir}/teal.toml 644"
        "${generated}/bash/vaht ${completions_dir}/bash-completion/completions/vaht 644"
        "${generated}/bash/vaht-audio ${completions_dir}/bash-completion/completions/vaht-audio 644"
        "${generated}/zsh/_vaht ${completions_dir}/zsh/site-functions/_vaht 644"
        "${generated}/zsh/_vaht-audio ${completions_dir}/zsh/site-functions/_vaht-audio 644"
        "${generated}/fish/vaht.fish ${completions_dir}/fish/vendor_completions.d/vaht.fish 644"
        "${generated}/fish/vaht-audio.fish ${completions_dir}/fish/vendor_completions.d/vaht-audio.fish 644"
        "data/vaht-settings.desktop ${application_dir}/vaht-settings.desktop 644"
        "data/vaht-outputs.desktop ${application_dir}/vaht-outputs.desktop 644"
        "data/vaht-bindings.desktop ${application_dir}/vaht-bindings.desktop 644"
        "data/vaht-rules.desktop ${application_dir}/vaht-rules.desktop 644"
        "data/vaht-menus.desktop ${application_dir}/vaht-menus.desktop 644"
        "data/vaht-run.desktop ${application_dir}/vaht-run.desktop 644"
        "data/vaht-command.desktop ${application_dir}/vaht-command.desktop 644"
        "data/vaht-title.desktop ${application_dir}/vaht-title.desktop 644"
        "README.md ${doc_dir}/README.md 644"
        "DESIGN.md ${doc_dir}/DESIGN.md 644"
        "docs/scripting.md ${doc_dir}/scripting.md 644"
        "examples/tutorial/drag-between-outputs ${doc_dir}/examples/tutorial/drag-between-outputs 755"
        "examples/tutorial/configuration/settings.toml ${doc_dir}/examples/tutorial/configuration/settings.toml 644"
        "LICENSE ${license_dir}/LICENSE 644"
    )
fi

if [[ ${action} == uninstall ]]; then
    for window in "${windows[@]}"; do
        if [[ -L ${bin_dir}/${window} ]]; then
            rm -v -- "${bin_dir}/${window}"
        fi
    done
    for entry in "${files[@]}"; do
        read -r _source destination _mode <<<"${entry}"
        if [[ -e ${destination} ]]; then
            rm -v -- "${destination}"
        fi
    done
    if [[ -n ${man_dir} ]]; then
        for page in "${man_dir}"/vaht*.1; do
            [[ -e ${page} ]] && rm -v -- "${page}"
        done
    fi
    compile_schemas
    for directory in "${doc_dir}/examples/tutorial/configuration" \
        "${doc_dir}/examples/tutorial" "${doc_dir}/examples" "${doc_dir}" "${license_dir}" "${styles_dir}" "${palettes_dir}" "${palettes_dir%/*}"; do
        [[ -n ${directory} && -d ${directory} ]] && rmdir --ignore-fail-on-non-empty -- "${directory}"
    done
    exit 0
fi

if [[ ${build} == yes ]]; then
    tools/build-release --locked
fi
for program in vaht vaht-gui vaht-audio; do
    if [[ ! -x ${built}/${program} ]]; then
        echo "install.sh: ${built}/${program} is not built; run without --no-build" >&2
        exit 1
    fi
done

# Completions and man pages come from the built programs' own command lines.
if [[ -n ${session_dir} ]]; then
    rm -rf -- "${generated}"
    mkdir -p -- "${generated}/bash" "${generated}/zsh" "${generated}/fish" "${generated}/man"
    for program in vaht vaht-audio; do
        generate=("${built}/vaht" generate completions --program "${program}")
        "${generate[@]}" bash >"${generated}/bash/${program}"
        "${generate[@]}" zsh >"${generated}/zsh/_${program}"
        "${generate[@]}" fish >"${generated}/fish/${program}.fish"
    done
    "${built}/vaht" generate man "${generated}/man" >/dev/null
fi

for entry in "${files[@]}"; do
    read -r source destination file_mode <<<"${entry}"
    install -Dm"${file_mode}" -- "${source}" "${destination}"
    echo "installed ${destination}"
done
for window in "${windows[@]}"; do
    ln -sfn vaht-gui "${bin_dir}/${window}"
    echo "linked ${bin_dir}/${window}"
done
if [[ -n ${man_dir} ]]; then
    for page in "${generated}"/man/*.1; do
        install -Dm644 -- "${page}" "${man_dir}/${page##*/}"
        echo "installed ${man_dir}/${page##*/}"
    done
fi

compile_schemas

# The right to run input and drawing ahead of other programs, so that one
# keeping every processor busy does not make vaht miss refreshes. Only root can
# give it, and a package does once its files are in place. vaht runs without it.
if [[ ${mode} == system && -z ${destdir} ]]; then
    setcap cap_sys_nice+ep "${bin_dir}/vaht" ||
        echo "note: vaht was not let run ahead of other programs (setcap failed)" >&2
elif [[ ${mode} == user ]]; then
    echo "note: to let vaht run ahead of other programs: sudo setcap cap_sys_nice+ep ${bin_dir}/vaht" >&2
fi

if [[ ${mode} == user && ":${PATH}:" != *":${bin_dir}:"* ]]; then
    echo "note: ${bin_dir} is not in PATH; add it to run vaht by name" >&2
fi
