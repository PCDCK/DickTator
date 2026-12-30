"""Finder layout for dmgbuild. All artwork is provided by the release build."""

import os

app = defines["app"]
files = [app]
symlinks = {"Applications": "/Applications"}
icon = os.path.join(app, "Contents", "Resources", "DickTator.icns")
background = defines["background"]
format = "UDZO"
window_rect = ((160, 160), (620, 360))
icon_locations = {"DickTator.app": (150, 165), "Applications": (470, 165)}
icon_size = 108
text_size = 14
default_view = "icon-view"
show_sidebar = show_toolbar = show_status_bar = False
