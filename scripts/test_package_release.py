import os
import pathlib
import time
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile


class ReleasePackaging(unittest.TestCase):
    def test_reproducibility_and_portable_metadata(self):
        script = pathlib.Path(__file__).with_name('package-release.py')
        with tempfile.TemporaryDirectory() as temp:
            base = pathlib.Path(temp)
            for platform in ('linux-x86_64', 'macos-aarch64', 'windows-x86_64'):
                with self.subTest(platform=platform):
                    suffix = '.exe' if platform.startswith('windows') else ''
                    files = {
                        'oxidj-cli' + suffix: ('target/release/oxidj-cli' + suffix, b'cli\x00bytes'),
                        'oxidj-library-ui' + suffix: ('prototypes/oxidj-library-ui/target/release/oxidj-library-ui' + suffix, b'ui\x00bytes'),
                        'README.md': ('docs/release-readme.md', b'readme\n'),
                        'LICENSE': ('LICENSE', b'license\n'),
                    }
                    archives = []
                    for i in range(2):
                        root = base / platform / str(i)
                        for relative, content in files.values():
                            path = root / relative
                            path.parent.mkdir(parents=True, exist_ok=True)
                            path.write_bytes(content)
                            path.chmod(0o600 if i == 0 else 0o777)
                            os.utime(path, (946684800 + i * 100000,) * 2)
                        output = root / 'out'
                        subprocess.run([sys.executable, '-B', str(script), platform, str(output), '--root', str(root)], check=True)
                        extension = 'zip' if suffix else 'tar.gz'
                        archives.append(output / f'oxidj-{platform}.{extension}')
                        if i == 0:
                            time.sleep(1.1)
                    self.assertEqual(archives[0].read_bytes(), archives[1].read_bytes())
                    if suffix:
                        with zipfile.ZipFile(archives[0]) as archive:
                            self.assertEqual(archive.namelist(), list(files))
                            for info in archive.infolist():
                                self.assertEqual(info.date_time, (1980, 1, 1, 0, 0, 0))
                                self.assertEqual(info.compress_type, zipfile.ZIP_DEFLATED)
                                self.assertEqual(info.create_system, 3)
                                self.assertEqual(info.external_attr >> 16, 0o100755 if info.filename.startswith('oxidj-') else 0o100644)
                                self.assertEqual(archive.read(info), files[info.filename][1])
                    else:
                        self.assertEqual(archives[0].read_bytes()[4:8], b'\0' * 4)
                        with tarfile.open(archives[0], 'r:gz') as archive:
                            self.assertEqual(archive.getnames(), list(files))
                            for info in archive:
                                self.assertTrue(info.isfile())
                                self.assertEqual((info.uid, info.gid, info.uname, info.gname, info.mtime), (0, 0, '', '', 0))
                                self.assertEqual(info.mode, 0o755 if info.name.startswith('oxidj-') else 0o644)
                                self.assertEqual(archive.extractfile(info).read(), files[info.name][1])

    def test_missing_input_fails_for_each_platform(self):
        script = pathlib.Path(__file__).with_name('package-release.py')
        with tempfile.TemporaryDirectory() as temp:
            base = pathlib.Path(temp)
            for platform in ('linux-x86_64', 'macos-aarch64', 'windows-x86_64'):
                with self.subTest(platform=platform):
                    suffix = '.exe' if platform.startswith('windows') else ''
                    root = base / platform
                    for relative in ('target/release/oxidj-cli' + suffix,
                                     'prototypes/oxidj-library-ui/target/release/oxidj-library-ui' + suffix,
                                     'docs/release-readme.md', 'LICENSE'):
                        path = root / relative
                        path.parent.mkdir(parents=True, exist_ok=True)
                        path.write_bytes(b'input')
                    (root / 'LICENSE').unlink()
                    output = root / 'out'
                    result = subprocess.run([sys.executable, '-B', str(script), platform, str(output), '--root', str(root)], capture_output=True)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn(b'FileNotFoundError', result.stderr)
                    self.assertFalse(output.exists())

    def test_linux_archive_contains_cli_ui_readme_and_license(self):
        root = pathlib.Path(__file__).resolve().parents[1]
        with tempfile.TemporaryDirectory() as temp:
            base = pathlib.Path(temp)
            cli = base / 'target/release/oxidj-cli'
            ui = base / 'prototypes/oxidj-library-ui/target/release/oxidj-library-ui'
            for binary in (cli, ui):
                binary.parent.mkdir(parents=True, exist_ok=True)
                binary.write_bytes(b'example binary')
            (base / 'LICENSE').write_text('test licence')
            (base / 'docs').mkdir()
            (base / 'docs/release-readme.md').write_text('test readme')
            subprocess.run([sys.executable, str(root / 'scripts/package-release.py'), 'linux-x86_64', str(base / 'out'), '--root', str(base)], check=True)
            with tarfile.open(base / 'out/oxidj-linux-x86_64.tar.gz') as archive:
                members = {m.name: m for m in archive.getmembers()}
                self.assertEqual(set(members), {'oxidj-cli', 'oxidj-library-ui', 'README.md', 'LICENSE'})
                self.assertTrue(members['oxidj-cli'].mode & 0o111)
                self.assertTrue(members['oxidj-library-ui'].mode & 0o111)


    def test_windows_and_macos_archives_and_missing_inputs(self):
        root = pathlib.Path(__file__).resolve().parents[1]
        script = root / 'scripts/package-release.py'
        with tempfile.TemporaryDirectory() as temp:
            base = pathlib.Path(temp)
            cmd = [sys.executable, str(script), 'windows-x86_64', str(base / 'out'), '--root', str(base)]
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            for name in ('oxidj-cli.exe', 'oxidj-library-ui.exe', 'oxidj-cli', 'oxidj-library-ui'):
                parent = base / ('target/release' if 'cli' in name else 'prototypes/oxidj-library-ui/target/release')
                parent.mkdir(parents=True, exist_ok=True)
                (parent / name).write_bytes(b'example binary')
            (base / 'LICENSE').write_text('test licence')
            (base / 'docs').mkdir()
            (base / 'docs/release-readme.md').write_text('test readme')
            subprocess.run(cmd, check=True)
            with zipfile.ZipFile(base / 'out/oxidj-windows-x86_64.zip') as archive:
                self.assertEqual(set(archive.namelist()), {'oxidj-cli.exe', 'oxidj-library-ui.exe', 'README.md', 'LICENSE'})
            subprocess.run([sys.executable, str(script), 'macos-aarch64', str(base / 'out'), '--root', str(base)], check=True)
            with tarfile.open(base / 'out/oxidj-macos-aarch64.tar.gz') as archive:
                self.assertEqual(set(archive.getnames()), {'oxidj-cli', 'oxidj-library-ui', 'README.md', 'LICENSE'})
                self.assertTrue(archive.getmember('oxidj-library-ui').mode & 0o111)


if __name__ == '__main__':
    unittest.main()
