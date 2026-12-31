"""The other program for scripts/test-wayland.sh: a window that gives a file
away, takes files, and says what happens to it."""

import sys

import gi

gi.require_version("Gdk", "4.0")
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gio, GLib, Gtk  # noqa: E402

file = Gio.File.new_for_path(sys.argv[1])
second = sys.argv[2]


def say(*what):
    print(*what, flush=True)


def names(files):
    return " ".join(f.get_basename() for f in files.get_files())


def content():
    return Gdk.ContentProvider.new_for_value(Gdk.FileList.new_from_list([file]))


def pasted(clipboard, result):
    try:
        say("pasted", names(clipboard.read_value_finish(result)))
    except GLib.Error as e:
        say("nothing to paste:", e.message)


def start(app):
    window = Gtk.ApplicationWindow(application=app, title="Peer", default_width=300, default_height=300)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    give, take = Gtk.Label(label="GIVE", vexpand=True), Gtk.Label(label="TAKE", vexpand=True)
    box.append(give)
    box.append(take)
    window.set_child(box)

    target = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
    target.connect("drop", lambda _, files, x, y: say("dropped", names(files)) or True)
    take.add_controller(target)
    source = Gtk.DragSource(actions=Gdk.DragAction.COPY)
    source.connect("prepare", lambda *_: content())
    give.add_controller(source)

    def key(_, value, *rest):
        clipboard = window.get_clipboard()
        if value == Gdk.KEY_p:
            clipboard.read_value_async(Gdk.FileList, 0, None, pasted)
        if value == Gdk.KEY_c:
            clipboard.set_content(content())
            say("copied")
        if value == Gdk.KEY_l:
            # As a menu does it, with the word of the desktop that it may come up.
            flags = Gio.AppInfoCreateFlags.SUPPORTS_STARTUP_NOTIFICATION
            info = Gio.AppInfo.create_from_commandline(second, "platter", flags)
            info.launch([], window.get_display().get_app_launch_context())

    keys = Gtk.EventControllerKey()
    keys.connect("key-pressed", key)
    window.add_controller(keys)
    window.present()
    say("ready")


app = Gtk.Application(application_id="x.Peer", flags=Gio.ApplicationFlags.NON_UNIQUE)
app.connect("activate", start)
app.run([])
