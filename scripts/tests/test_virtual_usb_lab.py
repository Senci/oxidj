#!/usr/bin/env python3
"""Safety boundary for the owner-operated virtual USB lab; no mounts or formatting."""
import pathlib
import subprocess
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parents[1] / "virtual-usb-lab.sh"


import importlib.util
import json
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location("virtual_usb_lab", SCRIPT.with_name("virtual_usb_lab.py"))
assert SPEC is not None and SPEC.loader is not None
lab = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lab)


class MountCommands:
    """Simulated external OS boundary only: never calls mount/mkfs/sudo."""
    def __init__(self, wrong_backing=False, fail_unmount=False):
        self.mounted = False
        self.wrong_backing = wrong_backing
        self.fail_unmount = fail_unmount
        self.mount_modes = []
        self.unmounts = self.formats = 0
        self.ro = False
        self.image = self.target = None
        self.fs = "vfat"

    def __call__(self, args, **kwargs):
        args = [str(x) for x in args]
        if args[0].startswith("mkfs."):
            self.formats += 1
            self.fs = "vfat" if args[0] == "mkfs.fat" else "exfat"
        elif args[:2] == ["sudo", "mount"]:
            self.image, self.target = args[-2:]
            self.mounted = True
            self.ro = "ro" in args[args.index("-o") + 1].split(",")
            self.mount_modes.append(self.ro)
        elif args[:2] == ["sudo", "umount"]:
            if self.fail_unmount:
                raise subprocess.CalledProcessError(1, args)
            self.mounted = False
            self.unmounts += 1
        elif args[0] == "findmnt":
            if not self.mounted:
                raise subprocess.CalledProcessError(1, args)
            return subprocess.CompletedProcess(args, 0, json.dumps({"filesystems": [{
                "source": "/dev/loop9", "target": self.target, "fstype": self.fs,
                "options": "ro,nodev,nosuid,noexec" if self.ro else "rw,nodev,nosuid,noexec"}]}), "")
        elif args[0] == "losetup":
            entries = [{"name": "/dev/loop9", "back-file": "/wrong" if self.wrong_backing else self.image}] if self.mounted else []
            return subprocess.CompletedProcess(args, 0, json.dumps({"loopdevices": entries}), "")
        else:
            raise AssertionError(f"unexpected OS command: {args}")
        return subprocess.CompletedProcess(args, 0, "", "")


class VirtualUsbSafety(unittest.TestCase):
    def test_directory_failure_cleans_partial_output(self):
        import os
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp) / "lab"
            root.mkdir()
            def failed_prepare(host):
                (host / "partial").write_bytes(b"incomplete")
                raise OSError("injected preparation failure")
            with patch.object(lab.tempfile, "mkdtemp", return_value=str(root)), \
                 patch.object(lab, "prepare", side_effect=failed_prepare), \
                 patch.object(lab.signal, "signal"), \
                 patch.object(lab.sys, "argv", ["lab", "--directory"]):
                with self.assertRaisesRegex(OSError, "injected preparation failure"):
                    lab.main()
            self.assertFalse(root.exists())

    def test_root_refused_before_any_work(self):
        with patch.object(lab.os, "geteuid", return_value=0), \
             patch.object(lab.tempfile, "mkdtemp") as create:
            with self.assertRaisesRegex(RuntimeError, "ordinary user"):
                lab.main()
            create.assert_not_called()

    def test_missing_mount_refuses_before_export(self):
        fake = MountCommands()
        original = fake.__call__
        def absent(args, **kwargs):
            if [str(x) for x in args][:2] == ["sudo", "mount"]:
                return subprocess.CompletedProcess(args, 0, "", "")
            return original(args, **kwargs)
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(RuntimeError, "mount absent"):
                with lab.ImageSession(pathlib.Path(tmp), "fat32", runner=absent) as session:
                    session.mount(False)

    def test_both_image_filesystems_export_then_verify_after_readonly_remount(self):
        fake = MountCommands()
        with tempfile.TemporaryDirectory() as tmp:
            with patch.object(lab, "exercise", return_value={"xml": b"bytes"}) as export:
                def reopened(volume, snapshot):
                    self.assertTrue(fake.mounted and fake.ro)
                    self.assertEqual(snapshot, {"xml": b"bytes"})
                with patch.object(lab, "verify", side_effect=reopened) as verify:
                    lab.image_workflow(pathlib.Path(tmp), "cli", "catalog", runner=fake)
                self.assertEqual(export.call_count, 2)
                self.assertEqual(verify.call_count, 2)
            self.assertEqual(fake.mount_modes, [False, True, False, True])
            self.assertFalse(fake.mounted)

    def test_cleanup_refuses_mounted_descendants(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp) / "lab"
            root.mkdir()
            (root / "sentinel").write_bytes(b"keep")
            def mounted(args):
                return subprocess.CompletedProcess(args, 0, json.dumps({"filesystems": [
                    {"target": str(root / "unexpected")}]}), "")
            with self.assertRaisesRegex(RuntimeError, "preserve"):
                lab.cleanup(root, [], runner=mounted)
            self.assertEqual((root / "sentinel").read_bytes(), b"keep")

    def test_image_lifecycle_revalidates_readonly_and_releases(self):
        fake = MountCommands()
        with tempfile.TemporaryDirectory() as tmp:
            session = lab.ImageSession(pathlib.Path(tmp), "fat32", runner=fake)
            with session:
                session.mount(False)
                session.unmount()
                session.mount(True)
            self.assertFalse(fake.mounted)
            self.assertEqual(fake.mount_modes, [False, True])
            self.assertEqual(fake.unmounts, 2)

    def test_wrong_backing_preserves_mount_instead_of_unmounting_unknown_device(self):
        fake = MountCommands(wrong_backing=True)
        with tempfile.TemporaryDirectory() as tmp:
            session = lab.ImageSession(pathlib.Path(tmp), "exfat", runner=fake)
            with self.assertRaisesRegex(RuntimeError, "preserve"):
                with session:
                    session.mount(False)
            self.assertTrue(fake.mounted)
            self.assertEqual(fake.unmounts, 0)
            self.assertTrue(session.image.exists())

    def test_export_failure_releases_owned_mount(self):
        fake = MountCommands()
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(OSError, "injected write failure"):
                with lab.ImageSession(pathlib.Path(tmp), "fat32", runner=fake) as session:
                    session.mount(False)
                    raise OSError("injected write failure")
            self.assertFalse(fake.mounted)
            self.assertEqual(fake.unmounts, 1)

    def test_unmount_failure_preserves_image(self):
        fake = MountCommands(fail_unmount=True)
        with tempfile.TemporaryDirectory() as tmp:
            session = lab.ImageSession(pathlib.Path(tmp), "fat32", runner=fake)
            with self.assertRaisesRegex(RuntimeError, "preserve"):
                with session:
                    session.mount(False)
            self.assertTrue(session.image.exists())

    def test_existing_image_is_not_formatted(self):
        fake = MountCommands()
        with tempfile.TemporaryDirectory() as tmp:
            image = pathlib.Path(tmp) / "fat32.img"
            image.write_bytes(b"sentinel")
            with self.assertRaises(FileExistsError):
                with lab.ImageSession(pathlib.Path(tmp), "fat32", runner=fake):
                    pass
            self.assertEqual(image.read_bytes(), b"sentinel")
            self.assertEqual(fake.formats, 0)

    def test_directory_cli_smoke_and_cleanup(self):
        with tempfile.TemporaryDirectory() as tmp:
            import os
            env = dict(os.environ, TMPDIR=tmp)
            result = subprocess.run(["bash", str(SCRIPT), "--directory"],
                                    env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("PASS directory: CLI import/export, reopen, audio, no-clobber, corruption", result.stdout)
            self.assertIn("PASS corruption controls: metadata, audio bytes, playlist order", result.stdout)
            self.assertIn("PASS bounded write failure (RLIMIT_FSIZE, not ENOSPC)", result.stdout)
            self.assertEqual(list(pathlib.Path(tmp).glob("oxidj-usb-lab-*")), [])

    def test_existing_image_and_device_arguments_are_refused_unchanged(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = pathlib.Path(tmp) / "existing.img"
            image.write_bytes(b"sentinel")
            for args in (["--image", str(image)], ["--device", "/dev/null"]):
                result = subprocess.run(["bash", str(SCRIPT), *args], capture_output=True)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"unsupported argument", result.stderr)
                self.assertEqual(image.read_bytes(), b"sentinel")


if __name__ == "__main__":
    unittest.main()
