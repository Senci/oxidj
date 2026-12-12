#!/usr/bin/env python3
"""Disposable synthetic USB lab. Invoked via virtual-usb-lab.sh, never as root."""
import json
import math
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import re
import signal
import stat
from urllib.parse import unquote, urlsplit
import wave
# Only our bounded synthetic CLI output is parsed; no external/private XML input.
import xml.etree.ElementTree as ET

REPO = Path(__file__).resolve().parents[1]


def run(args, **kwargs):
    return subprocess.run([str(x) for x in args], check=True, text=True,
                          capture_output=True, **kwargs)


def prepare(host):
    """Keep SQLite on host: its new-catalog publisher needs hard links."""
    pdb = host / "export.pdb"
    run(["cargo", "test", "-p", "oxidj-cli", "--test", "library_import_export",
         "emit_virtual_usb_lab_fixture", "--", "--exact", "--ignored"],
        cwd=REPO, env=dict(os.environ, OXIDJ_USB_LAB_FIXTURE=str(pdb)))
    build = run(["cargo", "build", "-p", "oxidj-cli", "--bin", "oxidj-cli",
                 "--message-format=json"], cwd=REPO)
    binaries = [m["executable"] for line in build.stdout.splitlines()
                if (m := json.loads(line)).get("reason") == "compiler-artifact"
                and m.get("executable") and m["target"]["name"] == "oxidj-cli"]
    cli = Path(binaries[-1])
    catalog = host / "catalog.sqlite"
    run([cli, "catalog", "import-library", "--pdb", pdb, "--catalog", catalog])
    return cli, catalog


def audio_bytes(letter):
    # Genuine PCM WAV, 1 s at 8 kHz, distinct pitches. No copyrighted media.
    frequency = {"A": 220, "B": 330, "C": 440}[letter]
    pcm = b"".join(struct.pack("<h", round(6000 * math.sin(2 * math.pi * frequency * i / 8000)))
                   for i in range(8000))
    return (b"RIFF" + struct.pack("<I", 36 + len(pcm)) + b"WAVEfmt "
            + struct.pack("<IHHIIHH", 16, 1, 1, 8000, 16000, 2, 16)
            + b"data" + struct.pack("<I", len(pcm)) + pcm)


def verify(volume, expected_bytes=None):
    """Independent stdlib XML/WAV decoder; no production parser/serializer."""
    xml = volume / "library.xml"
    root = ET.parse(xml).getroot()
    collection = root.find("COLLECTION")
    assert collection is not None and collection.attrib["Entries"] == "3", "collection count"
    tracks = collection.findall("TRACK")
    assert len(tracks) == 3, "track count"
    for track, letter, bpm in zip(tracks, "ABC", ("128.00", "90.50", "100.00")):
        for key, value in {"TrackID": str("ABC".index(letter) + 1), "Name": f"Lab {letter}",
                           "Artist": "Synthetic Artist", "TotalTime": "1", "Size": "16044",
                           "SampleRate": "8000", "AverageBpm": bpm,
                           "Comments": "Synthetic & disposable"}.items():
            assert track.attrib.get(key) == value, f"metadata {key}"
        location = urlsplit(track.attrib["Location"])
        assert (location.scheme, location.netloc) == ("file", "localhost"), "location host"
        relative = unquote(location.path).lstrip("/")
        assert relative == f"Contents/Lab {letter}.wav", "location path"
        path = volume / relative
        assert path.read_bytes() == audio_bytes(letter), "audio bytes"
        with wave.open(str(path), "rb") as wav:
            assert (wav.getnchannels(), wav.getsampwidth(), wav.getframerate(), wav.getnframes()) == (1, 2, 8000, 8000), "playable PCM"
    def node(element):
        if element.attrib["Type"] == "0":
            children = element.findall("NODE")
            assert int(element.attrib["Count"]) == len(children), "folder count"
            return (element.attrib["Name"], [node(c) for c in children])
        keys = [t.attrib["Key"] for t in element.findall("TRACK")]
        assert int(element.attrib["Entries"]) == len(keys), "playlist count"
        return (element.attrib["Name"], keys)
    assert node(root.find("PLAYLISTS/NODE")) == ("ROOT", [
        ("Top", ["2", "1", "1"]), ("Folder", [("Inner First", ["3"]),
        ("Inner Second", ["1", "2"]), ("Empty Folder", [])]), ("Empty Playlist", [])]), "playlist order/tree"
    files = [Path("library.xml"), *(Path(f"Contents/Lab {x}.wav") for x in "ABC")]
    snapshot = {str(p): (volume / p).read_bytes() for p in files}
    if expected_bytes is not None:
        assert snapshot == expected_bytes, "reopened bytes changed"
    return snapshot


def exercise(cli, catalog, volume, host):
    (volume / "Contents").mkdir()
    for letter in "ABC":
        with (volume / f"Contents/Lab {letter}.wav").open("xb") as f:
            f.write(audio_bytes(letter))
    command = [cli, "catalog", "export-library-xml", "--catalog", catalog,
               "--output", volume / "library.xml"]
    run(command)  # Export DIRECTLY on the target filesystem, not host + copy.
    snapshot = verify(volume)
    refused = subprocess.run([str(x) for x in command], capture_output=True, text=True)
    assert refused.returncode != 0 and "refusing to overwrite existing output" in refused.stderr, "no-clobber refusal"
    verify(volume, snapshot)
    # Corrupted copy stays on host even for a read-only remounted volume.
    corrupt = host / "corrupt"
    shutil.copytree(volume / "Contents", corrupt / "Contents")
    (corrupt / "library.xml").write_bytes(snapshot["library.xml"].replace(b'Name="Lab A"', b'Name="Wrong"'))
    try:
        verify(corrupt)
    except AssertionError as error:
        assert str(error) == "metadata Name", str(error)
    else:
        raise AssertionError("corruption control accepted bad metadata")
    (corrupt / "library.xml").write_bytes(snapshot["library.xml"])
    audio = corrupt / "Contents/Lab A.wav"
    audio.write_bytes(audio_bytes("A")[:-1] + b"X")
    try:
        verify(corrupt)
    except AssertionError as error:
        assert str(error) == "audio bytes", str(error)
    else:
        raise AssertionError("corruption control accepted bad audio")
    audio.write_bytes(audio_bytes("A"))
    tree = ET.fromstring(snapshot["library.xml"])
    playlist = tree.find("PLAYLISTS/NODE/NODE")
    assert playlist is not None, "missing synthetic playlist"
    members = list(playlist)
    playlist[:] = [members[1], members[0], members[2]]
    ET.ElementTree(tree).write(corrupt / "library.xml", encoding="utf-8")
    try:
        verify(corrupt)
    except AssertionError as error:
        assert str(error) == "playlist order/tree", str(error)
    else:
        raise AssertionError("corruption control accepted reordered members")
    shutil.rmtree(corrupt)
    print("PASS corruption controls: metadata, audio bytes, playlist order")
    bounded_write_failure(cli, catalog, volume)
    verify(volume, snapshot)
    return snapshot


def bounded_write_failure(cli, catalog, volume):
    """Inject EFBIG in the CLI child only; never fill the host filesystem."""
    import resource
    def limit_child():
        signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
        resource.setrlimit(resource.RLIMIT_FSIZE, (128, 128))
    before = sorted(p.name for p in volume.iterdir())
    # Keep WAL shared-memory files materialised before imposing the child limit;
    # otherwise SQLite setup, not export publication, can hit EFBIG first.
    import sqlite3
    connection = sqlite3.connect(f"file:{catalog}?mode=ro", uri=True)
    try:
        connection.execute("BEGIN")
        connection.execute("SELECT name FROM sqlite_master").fetchall()
        result = subprocess.run([str(cli), "catalog", "export-library-xml", "--catalog",
                                 str(catalog), "--output", str(volume / "failed.xml")],
                                capture_output=True, text=True, preexec_fn=limit_child,
                                env=dict(os.environ, LC_ALL="C"))
    finally:
        connection.close()
    assert result.returncode != 0 and "File too large" in result.stderr, f"write failure: {result.stderr}"
    assert sorted(p.name for p in volume.iterdir()) == before, "failed export left files"
    print("PASS bounded write failure (RLIMIT_FSIZE, not ENOSPC)")


class ImageSession:
    """Owner-only OS boundary; tests replace runner, never invoke privileges.

    mount -o loop owns automatic loop allocation/detach. If identity or cleanup
    is uncertain, preserve everything rather than traverse a mounted tree.
    """
    def __init__(self, host, kind, runner=run):
        if kind not in ("fat32", "exfat"):
            raise ValueError("unsupported filesystem")
        self.host = host.resolve()
        self.image = self.host / f"{kind}.img"
        self.target = self.host / f"{kind}-mount"
        self.kind = kind
        self.fs = "vfat" if kind == "fat32" else "exfat"
        self.run = runner
        self.readonly = False

    def __enter__(self):
        # No supplied path is ever formatted. The containing directory is new,
        # private and owned by this process; creation is exclusive/no-follow.
        with self.image.open("xb") as image:
            info = os.fstat(image.fileno())
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1:
                raise RuntimeError("not an exclusive regular image")
            image.truncate(96 * 1024 * 1024)
        self.target.mkdir()
        self.run((["mkfs.fat", "-F", "32"] if self.kind == "fat32" else ["mkfs.exfat"])
                 + [self.image])
        return self

    def mounted(self):
        try:
            result = self.run(["findmnt", "--json", "--mountpoint", self.target,
                               "--output", "SOURCE,FSTYPE,OPTIONS,TARGET"])
        except subprocess.CalledProcessError as error:
            if error.returncode == 1:
                return None
            raise
        entries = json.loads(result.stdout)["filesystems"]
        if len(entries) != 1:
            raise RuntimeError("ambiguous mount; preserve scratch")
        return entries[0]

    def loops(self):
        return json.loads(self.run(["losetup", "--json", "--associated", self.image,
                                   "--output", "NAME,BACK-FILE"]).stdout)["loopdevices"]

    def validate(self, entry):
        options = set(entry["options"].split(","))
        loops = self.loops()
        if not (entry["target"] == str(self.target)
                and entry["fstype"] == self.fs
                and re.fullmatch(r"/dev/loop[0-9]+", entry["source"])
                and {"nodev", "nosuid", "noexec"} <= options
                and ("ro" if self.readonly else "rw") in options
                and len(loops) == 1 and loops[0]["name"] == entry["source"]
                and Path(loops[0]["back-file"]).resolve() == self.image):
            raise RuntimeError("mount/backing/options mismatch; preserve scratch")

    def mount(self, readonly):
        if self.mounted() is not None or self.loops():
            raise RuntimeError("mount or loop already active; preserve scratch")
        self.readonly = readonly
        options = (f"loop,{'ro' if readonly else 'rw'},nosuid,nodev,noexec,"
                   f"uid={os.getuid()},gid={os.getgid()},fmask=0133,dmask=0022")
        self.run(["sudo", "mount", "-t", self.fs, "-o", options, self.image, self.target])
        entry = self.mounted()
        if entry is None:
            raise RuntimeError("mount absent; refusing host-directory writes")
        self.validate(entry)

    def unmount(self):
        entry = self.mounted()
        if entry is not None:
            self.validate(entry)  # Never unmount an unrelated filesystem.
            self.run(["sudo", "umount", self.target])
        if self.mounted() is not None or self.loops():
            raise RuntimeError("mount/loop still active; preserve scratch")

    def __exit__(self, *_):
        try:
            self.unmount()
        except BaseException as error:
            raise RuntimeError(f"cleanup uncertain; preserve scratch: {self.host}") from error


def image_workflow(host, cli, catalog, runner=run):
    sessions = []
    for kind in ("fat32", "exfat"):
        session = ImageSession(host, kind, runner=runner)
        sessions.append(session)
        with session:
            session.mount(False)
            snapshot = exercise(cli, catalog, session.target, host)
            session.unmount()
            session.mount(True)
            verify(session.target, snapshot)
    return sessions


def cleanup(host, sessions, keep=False, runner=run):
    """Never recursively remove a tree with any mount or associated loop."""
    entries = json.loads(runner(["findmnt", "--json", "--list", "--output", "TARGET"]).stdout)["filesystems"]
    for entry in entries:
        target = Path(entry["target"])
        if target == host or host in target.parents:
            raise RuntimeError(f"mount remains; preserve scratch: {host}")
    for session in sessions:
        if session.image.exists() and session.loops():
            raise RuntimeError(f"loop remains; preserve scratch: {host}")
    if not keep:
        shutil.rmtree(host)


def main():
    if os.geteuid() == 0:
        raise RuntimeError("Run as an ordinary user, not root")
    mode, = sys.argv[1:]
    if mode not in ("--directory", "--images", "--keep-images"):
        raise RuntimeError("unsupported argument")
    if mode != "--directory":
        for command in ("mkfs.fat", "mkfs.exfat", "sudo", "mount", "umount", "findmnt", "losetup"):
            if shutil.which(command) is None:
                raise RuntimeError(f"missing owner-terminal prerequisite: {command}")
    # SIGINT/SIGTERM unwind normal cleanup; SIGKILL/power loss cannot be caught.
    def interrupted(*_):
        raise KeyboardInterrupt("interrupted")
    signal.signal(signal.SIGTERM, interrupted)
    host = Path(tempfile.mkdtemp(prefix="oxidj-usb-lab-")).resolve()
    host.chmod(0o700)
    print(f"Private disposable scratch: {host}", flush=True)
    sessions = [ImageSession(host, kind) for kind in ("fat32", "exfat")]
    success = False
    try:
        cli, catalog = prepare(host)
        original = (host / "export.pdb").read_bytes()
        if mode == "--directory":
            volume = host / "directory"
            volume.mkdir()
            snapshot = exercise(cli, catalog, volume, host)
            verify(volume, snapshot)
            print("PASS directory: CLI import/export, reopen, audio, no-clobber, corruption")
        else:
            image_workflow(host, cli, catalog)
        assert (host / "export.pdb").read_bytes() == original, "source changed"
        success = True
    finally:
        if mode == "--directory":
            shutil.rmtree(host)
        else:
            cleanup(host, sessions, keep=success and mode == "--keep-images")
    if mode == "--keep-images":
        print(f"Unmounted synthetic images retained: {host}/fat32.img and {host}/exfat.img")
    if mode == "--directory":
        print("NOT RUN: mounted FAT32/exFAT, Windows VM, physical USB/CDJ/XDJ")
    else:
        print("PASS FAT32 + exFAT: direct CLI export, no-clobber, read-only remount, bytes")
        print("NOT RUN: Windows VM USB enumeration/Rekordbox, physical USB/CDJ/XDJ")


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as error:
        print(f"FAIL: {error}", file=sys.stderr)
        sys.exit(1)
