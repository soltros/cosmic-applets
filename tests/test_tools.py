import importlib.util
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("backend", Path(__file__).resolve().parents[1] / "src/bin/tools/backend.py")
tools = importlib.util.module_from_spec(spec)
spec.loader.exec_module(tools)


class PopupTests(unittest.TestCase):
    def setUp(self):
        tools.rows.clear()
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for name in ("config", "root", "home"):
            p = patch.object(tools, name, self.root)
            p.start()
            self.addCleanup(p.stop)

    def test_bookmarks(self):
        (self.root / ".gtk-bookmarks").write_text("smb://server/data My files\n")
        tools.places()
        self.assertIn(dict(label="My files", actions=(("Open", ["open", "smb://server/data"]),)), tools.rows)

    def test_launch_group(self):
        tools.custom("profiles")
        with patch.object(tools, "launch") as launch:
            tools.act(tools.rows[-1]["actions"][0][1])
            self.assertEqual(launch.call_count, 3)

    def test_argument_boundaries(self):
        (self.root / "commands.json").write_text(json.dumps({"Example": ["echo", "one two", "$HOME"]}))
        tools.custom("commands")
        with patch.object(tools, "launch") as launch:
            tools.act(tools.rows[-1]["actions"][0][1])
            launch.assert_called_once_with("echo", "one two", "$HOME")

    def test_pin(self):
        with patch.object(tools, "run", return_value=b"sample"):
            tools.act(["pin", "4"])
        pin, = (self.root / "pins").iterdir()
        self.assertEqual(pin.read_bytes(), b"sample")
        tools.act(["unpin", pin.stem])
        self.assertFalse(pin.exists())

    def test_devices(self):
        with patch.object(tools, "run", side_effect=["Mount(0): Disk -> file:///media/Disk", '{"blockdevices":[]}']):
            tools.devices()
        self.assertEqual(tools.rows[0]["actions"][1][1], ["gio","mount","-u","file:///media/Disk"])

    def test_mixer(self):
        stream = dict(index=7, properties={"application.name":"Player"}, volume={"left":{"value_percent":"30%"}}, mute=False)
        with patch.object(tools, "run", side_effect=["[]","[]",json.dumps([stream])]):
            tools.mixer()
        self.assertEqual(tools.rows[0]["actions"][1][1], ["pactl","set-sink-input-volume","7","+5%"])

    def test_updates(self):
        with patch.object(tools.shutil,"which",return_value="yay"),patch.object(tools,"run",side_effect=["linux 1 -> 2",""]):
            tools.updates()
        self.assertEqual(tools.rows[1]["label"],"Arch · 1 updates")

    def test_monitor(self):
        tools.monitor()
        self.assertTrue(tools.rows[0]["label"].startswith("CPU"))

    def test_settings(self):
        with patch.object(tools.shutil,"which",return_value=None):
            tools.quick()
        self.assertEqual(len(tools.rows),4)
