# Packs files that scripts/stage.sh has put together; scripts/package-rpm.sh
# gives the version, the licence and the folder.
%global debug_package %{nil}
%global __strip /bin/true
%global _build_id_links none

Name:           platter
Version:        %{ver}
Release:        1
Summary:        Fast, drive-first file manager
License:        %{lic}
%{?home:URL:    %{home}}
# Opened while it runs, so that rpm cannot see them. Written as the names of
# the libraries, which are the same in Fedora, openSUSE and RHEL.
Requires:       libEGL.so.1()(64bit)
Requires:       libGL.so.1()(64bit)
Requires:       libX11.so.6()(64bit)
Requires:       libX11-xcb.so.1()(64bit)
Requires:       libXcursor.so.1()(64bit)
Requires:       libXi.so.6()(64bit)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       libxkbcommon-x11.so.0()(64bit)
Requires:       libwayland-client.so.0()(64bit)
Requires:       libwayland-egl.so.1()(64bit)
Requires:       hicolor-icon-theme
Recommends:     udisks2
Recommends:     xdg-utils
Recommends:     poppler-utils
Suggests:       gvfs-fuse
Suggests:       gvfs-smb

%description
Platter opens on your drives and shows how full each one is, and what is using
the space on it. It has a list, icons with thumbnails, columns and more, tabs, two
folders side by side, and a quick look at most kinds of files.

Copying and moving can be paused and stopped, asks before it replaces anything,
and can be undone. Archives are made and unpacked without other programs.

%install
cp -a %{staged}/. %{buildroot}/

%files
%dir %{_datadir}/doc/platter
%doc %{_datadir}/doc/platter/*
%{_bindir}/platter
%{_datadir}/applications/*.desktop
%{_datadir}/metainfo/*.metainfo.xml
%{_datadir}/icons/hicolor/*/apps/*
%{_mandir}/man1/platter.1*
%{_datadir}/polkit-1/actions/*.policy

%changelog
* %{day} %{packager_line} - %{ver}-1
- See /usr/share/doc/platter/CHANGELOG.md
