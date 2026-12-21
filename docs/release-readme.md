# OxiDJ pre-release archives

These experimental archives contain the provisional library UI and CLI; they are not production-qualified. Back up your library and test on copies. Archives are unsigned; macOS builds are not notarized. Your operating system may warn or refuse to open them. No installer is included.

Unpack the archive to a writable local directory. Run `oxidj-cli --help` for the CLI. Run `oxidj-library-ui --db PATH` to open or create a catalog at an explicit local path; without `--db`, the UI uses `oxidj-library.sqlite` in its current working directory. The UI opens an audio output when available.

Linux requires x86-64 and a compatible glibc. The GitHub release workflow builds on Ubuntu 22.04. Local builds can require a newer glibc; check the build notes for your archive. The UI also needs a graphical session and audio/display libraries including ALSA, XKB/XKB-X11, EGL and OpenGL/Mesa. On Ubuntu 22.04 install `libasound2 libxkbcommon-x11-0 libegl1 libgl1-mesa-dri` for the hosted build. JACK requires a JACK-enabled build and runtime.

Windows x86-64 and macOS Apple Silicon native builds are provisional, not platform-qualified. Linux-only storage admission currently refuses some library-import destinations on other platforms. The build does not qualify interoperability, audio devices, accessibility or performance.

For GitHub downloads, use `SHA256SUMS` from the same release. For local builds, use the checksum supplied with that archive. Checksums detect corruption but are not signatures.
