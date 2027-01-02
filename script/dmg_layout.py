"""Regenerate the Finder layout with ds-store 1.3.1. Release builds use the saved template."""
from pathlib import Path

from ds_store import DSStore

layout = Path(__file__).resolve().parents[1] / "assets/Watra.dmg-layout"
with DSStore.open(str(layout), "w+") as store:
    store["."]["vSrn"] = ("long", 1)
    store["."]["icvl"] = ("type", b"icnv")
    store["."]["bwsp"] = {
        "WindowBounds": "{{180, 160}, {520, 262}}",
        "ShowToolbar": False,
        "ShowSidebar": False,
        "ShowPathbar": False,
        "ShowStatusBar": False,
        "ShowTabView": False,
        "ContainerShowSidebar": False,
    }
    store["."]["icvp"] = {
        "viewOptionsVersion": 1,
        "backgroundType": 0,
        "arrangeBy": "none",
        "iconSize": 112.0,
        "textSize": 14.0,
        "labelOnBottom": True,
        "showIconPreview": True,
        "showItemInfo": False,
        "gridSpacing": 100.0,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
    }
    store["Watra.app"]["Iloc"] = (134, 110)
    store["Applications"]["Iloc"] = (386, 110)
