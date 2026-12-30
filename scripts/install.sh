#!/bin/sh
# Install Platter for you only, or take it away again. No root needed.
#
#   ./install.sh                     into ~/.local
#   ./install.sh --prefix /opt/x     somewhere else
#   ./install.sh --uninstall         remove what this script has installed
#
# Your settings, bookmarks and files are never touched. If something that is not
# from this script is in the way, it says so and changes nothing. What you have
# changed in Platter's own files is kept next to them, as NAME.platter-saved.
#
# How it does that: share/doc/platter/installed-files holds the checksum and the
# path of every file. Only a file that is listed and still the same is replaced
# or removed. All new files are first written next to their places; before the
# first one is put there, installed-files.new says what they will be. So this can
# be interrupted at any point, and started again. Both lists begin with a line that
# says what they are. Another file with such a name is not from here, and stays.
set -eu
die() { echo "$*" >&2; exit 1; }
# Before anything else. Without one of them, this would go wrong half-way.
missing=
for t in basename cat chmod cut dirname find grep mkdir mv rm rmdir sed sha256sum sort; do
    command -v "$t" >/dev/null || missing="$missing $t"
done
[ -z "$missing" ] || die "This script needs programs that are missing here:$missing. Install them and run it again. Nothing was changed."
here=$(cd "$(dirname "$0")" && pwd -P)
prefix=$HOME/.local
remove=
while [ $# -gt 0 ]; do
    case $1 in
        --prefix) prefix=${2:?a folder is missing}; shift ;;
        --uninstall) remove=yes ;;
        -h | --help) sed -n '2,10s/^# \{0,1\}//p' "$0"; exit 0 ;;
        *) echo "There is no option $1." >&2; exit 2 ;;
    esac
    shift
done
line='
'
case $prefix in
    *"$line"*) echo "The path after --prefix has more than one line." >&2; exit 2 ;;
    /*) prefix=${prefix%/} ;;
    *) echo "Write the whole path after --prefix." >&2; exit 2 ;;
esac
sum() { sha256sum | cut -c1-64; }

# Two of these at once would be in each other's way, so the second one waits. The
# system lets go of the lock when the script ends, however it ends. Where there is
# no such lock, as on some servers, it goes on without.
if command -v flock >/dev/null && { exec 9<"$HOME"; } 2>/dev/null; then
    busy=0
    flock -n 9 2>/dev/null || busy=$?
    if [ "$busy" = 1 ]; then
        echo "Another install.sh is at work. Waiting for it to finish."
        flock 9 2>/dev/null || :
    fi
fi

# Where the prefix really is. A link that leads to it is fine.
locate() {
    base=$prefix
    [ ! -d "$prefix" ] || base=$(cd -P "$prefix/" && pwd -P)
    base=${base%/}
}
locate
list=share/doc/platter/installed-files
# The first line of both lists. `sha256sum -c` skips it.
head='# Files that install.sh of Platter has put here. Made by it, and removed by it.'
entry='^[0-9a-f]{64}  (bin|share)/.'
# The paths in such a list. Those of the first version have no checksums. Only
# what is below the prefix, whatever the list says.
paths() { sed 's/^[0-9a-f]\{64\}  //' | grep -E '^(bin|share)/.' | grep -vE '(^|/)\.\.?(/|$)|//' | LC_ALL=C sort -u; }

is() { [ -e "$1" ] || [ -L "$1" ]; }
listed() { printf '%s\n' "$known" | paths | grep -qxF -- "$1"; }

# Does the way to this file stay below the prefix, through folders only? What is
# missing of it will be made.
inside() {
    way=$(dirname "$1")
    while [ ! -d "$prefix/$way" ]; do
        ! is "$prefix/$way" || return 1
        [ "$way" != . ] || return 0
        way=$(dirname "$way")
    done
    case $(cd -P "$prefix/$way" 2>/dev/null && pwd -P)/ in "$base"/*) ;; *) return 1 ;; esac
}

# What there is at this path below the prefix.
state() {
    if ! inside "$1"; then echo outside
    elif ! is "$prefix/$1"; then echo nothing
    elif [ -d "$prefix/$1" ] && [ ! -L "$prefix/$1" ]; then echo folder
    elif ! listed "$1"; then echo other
    elif [ -L "$prefix/$1" ] || [ ! -f "$prefix/$1" ]; then echo changed
    elif printf '%s\n' "$known" "$wanted" | grep -qxF -- "$(sum < "$prefix/$1")  $1"; then echo ours
    else echo changed; fi
}

# Give a file another name, but never that of another one.
move() { ! is "$2" && mv -n -- "$1" "$2" && ! is "$1"; }

keep() {
    to=$prefix/$1.platter-saved
    count=1
    while is "$to"; do count=$((count + 1)); to=$prefix/$1.platter-saved$count; done
    move "$prefix/$1" "$to" || die "$prefix/$1 could not be renamed."
    echo "$prefix/$1 was not as this script had left it. It was kept as $to"
}

take_away() {
    case $(state "$1") in
        ours) rm -f -- "$prefix/$1" ;;
        changed) keep "$1" ;;
        outside) echo "$prefix/$1 was left alone: the way there leads out of $prefix." ;;
        folder) echo "$prefix/$1 was left alone: it is a folder now." ;;
    esac
}

# Where a new file is written before it is put in its place.
new() { echo "$(dirname "$1")/.$(basename "$1").platter-new"; }

# Is this a list that this script has written? Older versions did not say so in
# the first line, but the program itself was always on it.
our_list() {
    [ -f "$1" ] && [ ! -L "$1" ] || return 1
    [ "$(sed -n 1p "$1")" != "$head" ] || return 0
    sed 's/^[0-9a-f]\{64\}  //' "$1" | grep -qxF bin/platter
}

# The same for one that is still being written, so it can end anywhere.
our_part() {
    [ -s "$1" ] || return 0
    first=$(sed -n 1p "$1")
    # Older versions began with the first entry.
    [ "$first" = "$head" ] || printf '%s\n' "$first" | grep -qE "$entry" || return 1
    ! sed -e 1d -e '$d' "$1" | grep -qvE "$entry"
}

# What an earlier run that was interrupted has left there.
left_over() {
    n=$prefix/$(new "$1")
    [ -f "$n" ] && [ ! -L "$n" ] || return 1
    # Of all but the list itself, the list says that they were to be made.
    if [ "$1" = "$list" ]; then our_part "$n"
    else printf '%s\n' "$pending" | paths | grep -qxF -- "$1"; fi
}
clear_new() {
    { echo "$list"; printf '%s\n' "$pending" | paths; } | while IFS= read -r f; do
        ! inside "$f" || ! left_over "$f" || rm -f -- "$prefix/$(new "$f")"
    done
}

refresh() {
    inside share/applications/. && inside share/icons/hicolor/. || return 0
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$prefix/share/applications" 2>/dev/null || :
    fi
    if command -v gtk-update-icon-cache >/dev/null; then
        gtk-update-icon-cache -qtf "$prefix/share/icons/hicolor" 2>/dev/null || :
    fi
}

inside "$list" || die "$prefix/share/doc/platter leads out of $prefix. Nothing was changed."
for f in "$list" "$list.new"; do
    if is "$prefix/$f" && { [ -L "$prefix/$f" ] || [ ! -f "$prefix/$f" ]; }; then
        die "$prefix/$f is not a file. Nothing was changed."
    fi
    ! is "$prefix/$f" || our_list "$prefix/$f" ||
        die "$prefix/$f is there already, and not from this script. Nothing was changed. Move it away, or choose another folder with --prefix."
done
installed=$(cat "$prefix/$list" 2>/dev/null) || :
pending=$(cat "$prefix/$list.new" 2>/dev/null) || :
known=$installed$line$pending

# ~/.local/bin is not on the PATH everywhere, so the menu entry of this package
# gets the whole path, written as the rules for such files want it.
program=$(printf '%s' "$prefix/bin/platter" | sed -e 's/[\\"`$]/\\&/g' -e 's/\\/\\\\/g' -e 's/%/%%/g')
content() {
    case $1 in
        share/applications/*.desktop)
            while IFS= read -r l; do
                case $l in
                    Exec=platter | Exec=platter\ *) printf 'Exec="%s"%s\n' "$program" "${l#Exec=platter}" ;;
                    *) printf '%s\n' "$l" ;;
                esac
            done < "$here/$1" ;;
        *) cat "$here/$1" ;;
    esac
}
found=$(cd "$here" && find bin share -type f 2>/dev/null) || {
    [ -n "$remove" ] || die "The files of this package in $here could not be listed completely. Nothing was changed."
}
files=$(printf '%s\n' "$found" | paths) || :
[ -n "$remove" ] || printf '%s\n' "$files" | grep -qxF bin/platter ||
    die "This package is not complete: there is no bin/platter in $here. Nothing was changed."
# What this package puts there, listed like that.
wanted=$(printf '%s\n' "$files" | grep . | while IFS= read -r f; do printf '%s  %s\n' "$(content "$f" | sum)" "$f"; done)

if [ -n "$remove" ]; then
    is "$prefix/$list" || is "$prefix/$list.new" || die "Platter is not installed in $prefix by this script."
    clear_new
    printf '%s\n' "$known" | paths | while IFS= read -r f; do take_away "$f"; done
    rm -f -- "$prefix/$list" "$prefix/$list.new"
    rmdir "$prefix/share/doc/platter" 2>/dev/null || :
    refresh
    echo "Removed. Your settings are still in ${XDG_CONFIG_HOME:-$HOME/.config}/platter."
    exit 0
fi

[ -x "$here/bin/platter" ] || die "The program is not next to this script."
[ "$here" != "$base" ] || die "This is the folder that it would be installed into. Unpack it somewhere else."
"$here/bin/platter" --version >/dev/null || die "The program does not run on this system."
[ "$(printf '%s\n' "$wanted" | grep -cE "$entry")" = "$(printf '%s\n' "$files" | grep -c .)" ] ||
    die "The files of this package in $here could not be read. Nothing was changed."

# Look at everything before anything is changed.
bad=
say() { echo "$*" >&2; bad=yes; }
while IFS= read -r f; do
    case $(state "$f") in
        other) say "$prefix/$f is there already, and not from this script." ;;
        folder) say "$prefix/$f is a folder." ;;
        outside) say "$prefix/$(dirname "$f") leads out of $prefix, or is not a folder." ;;
    esac
done <<END
$files
END
while IFS= read -r f; do
    ! is "$prefix/$(new "$f")" || left_over "$f" || say "$prefix/$(new "$f") is in the way."
done <<END
$list
$files
END
[ -z "$bad" ] || die "Nothing was changed. Move these away, or choose another folder with --prefix."

# From here on it may be interrupted.
made=
placing=
tidy() {
    status=$?
    trap - EXIT
    while IFS= read -r n; do [ -z "$n" ] || rm -f -- "$prefix/$n"; done <<END
$made
END
    if [ -n "$placing" ]; then
        echo "It was interrupted. Every file is whole, but some may be of the version before. Run it again." >&2
    elif [ -z "$pending" ]; then
        rm -f -- "$prefix/$list.new"
        rmdir "$prefix/share/doc/platter" 2>/dev/null || :
    fi
    exit "$status"
}
trap tidy EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# Make an empty file next to the place of this one. `set -C`: never over another.
create() {
    n=$(new "$1")
    (set -C; printf '%s' "${2-}" > "$prefix/$n") || die "$prefix/$n could not be made. Nothing was changed."
    made=$made$line$n
}
# Put a list where it belongs, if what is there is still one of ours or nothing.
put_list() {
    ! is "$prefix/$1" || our_list "$prefix/$1" || die "$prefix/$1 is in the way now. It was not made by this script."
    mv -f -- "$prefix/$n" "$prefix/$1"
}
# Does the new list have all of this in it? If not, there was no room for it.
all_there() {
    [ "$(sed 1d "$prefix/$n" | sum)" = "$(printf '%s\n' "$1" | sum)" ] ||
        die "$prefix/$n could not be written completely. The drive is probably full. Nothing was changed."
}
mkdir -p "$prefix/$(dirname "$list")" || die "$prefix/$(dirname "$list") could not be made. Nothing was changed."
locate
clear_new
create "$list" "$head$line"
# It may have been interrupted more than once, so what is pending stays in it.
all=$(printf '%s\n' "$pending" "$wanted" | grep -E "$entry" | LC_ALL=C sort -u)
printf '%s\n' "$all" >> "$prefix/$n" || :
all_there "$all"
put_list "$list.new"
known=$known$line$wanted
while IFS= read -r f; do
    mkdir -p "$(dirname "$prefix/$f")"
    inside "$f" || die "$prefix/$(dirname "$f") leads out of $prefix. Nothing was changed."
    create "$f"
    content "$f" >> "$prefix/$n" || :
    printf '%s\n' "$wanted" | grep -qxF -- "$(sum < "$prefix/$n")  $f" || {
        # The same once more, without writing it: is it the drive or the package?
        printf '%s\n' "$wanted" | grep -qxF -- "$(content "$f" | sum)  $f" ||
            die "$here/$f could not be read, or it was changed just now. Nothing was changed in $prefix."
        die "$prefix/$n could not be written completely. The drive is probably full. Nothing was changed."
    }
    [ ! -x "$here/$f" ] || chmod +x "$prefix/$n"
    sync "$prefix/$n" 2>/dev/null || :
done <<END
$files
END

placing=yes
while IFS= read -r f; do
    n=$prefix/$(new "$f")
    s=$(state "$f")
    [ "$s" != changed ] || { keep "$f"; s=nothing; }
    case $s in
        # A rename: at any moment there is the old file or the new one.
        ours) mv -f -- "$n" "$prefix/$f" ;;
        nothing) move "$n" "$prefix/$f" || die "$prefix/$f could not be put there." ;;
        *) die "$prefix/$f is in the way now." ;;
    esac
done <<END
$files
END
# An older version may have had other files.
printf '%s\n' "$known" | paths | while IFS= read -r f; do
    printf '%s\n' "$files" | grep -qxF -- "$f" || take_away "$f"
done
create "$list" "$head$line"
printf '%s\n' "$wanted" >> "$prefix/$n" || :
[ "$(sed 1d "$prefix/$n" | sum)" = "$(printf '%s\n' "$wanted" | sum)" ] ||
    die "$prefix/$n could not be written completely. Platter is installed, but run this again to complete its list."
put_list "$list"
rm -f -- "$prefix/$list.new"
trap - EXIT
refresh
echo "Installed. Platter is in the applications menu, or start $prefix/bin/platter"
echo "It does not become the default file manager by itself; INSTALL.md says how."
