#!/usr/bin/env python3
"""Build an archive from the two native executables, without touching user data."""
import argparse
import gzip
from pathlib import Path
import shutil
import tarfile
import zipfile


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('platform', choices=['linux-x86_64', 'windows-x86_64', 'macos-aarch64'])
    parser.add_argument('output', type=Path)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    suffix = '.exe' if args.platform.startswith('windows') else ''
    files = {
        f'oxidj-cli{suffix}': args.root / f'target/release/oxidj-cli{suffix}',
        f'oxidj-library-ui{suffix}': args.root / f'prototypes/oxidj-library-ui/target/release/oxidj-library-ui{suffix}',
        'README.md': args.root / 'docs/release-readme.md',
        'LICENSE': args.root / 'LICENSE',
    }
    for file in files.values():
        if not file.is_file():
            raise FileNotFoundError(file)
    args.output.mkdir(parents=True, exist_ok=True)
    if suffix:
        with zipfile.ZipFile(args.output / f'oxidj-{args.platform}.zip', 'w', compression=zipfile.ZIP_DEFLATED) as archive:
            for name, file in files.items():
                info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
                info.create_system = 3  # Unix mode, independent of the packaging host.
                info.external_attr = (0o100755 if name.startswith('oxidj-') else 0o100644) << 16
                info.compress_type = zipfile.ZIP_DEFLATED
                with file.open('rb') as source, archive.open(info, 'w') as destination:
                    shutil.copyfileobj(source, destination)
    else:
        with (args.output / f'oxidj-{args.platform}.tar.gz').open('wb') as output:
            with gzip.GzipFile(filename='', mode='wb', fileobj=output, mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode='w') as archive:
                    for name, file in files.items():
                        info = tarfile.TarInfo(name)
                        info.size = file.stat().st_size
                        info.mode = 0o755 if name.startswith('oxidj-') else 0o644
                        info.uid = info.gid = info.mtime = 0
                        info.uname = info.gname = ''
                        with file.open('rb') as source:
                            archive.addfile(info, source)


if __name__ == '__main__':
    main()
