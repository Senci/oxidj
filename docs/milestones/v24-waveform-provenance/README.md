# v24 — Computed and vendor waveform provenance

Installed Linux `f63addb`, isolated Bot Screen, synthetic data only. The CLI imported a 64-second mono 48 kHz WAV and computed its waveform. A scratch helper used `Catalog::import_library` to associate 256 synthetic `RekordboxColourDetail` columns with the track URI. The columns read back exactly and the stored computed waveform was unchanged. This bypasses ANLZ decoding; it is not evidence of native Rekordbox parity.

Select the track and hide Decks. In Details, switch Mono to 3-band. The computed detail and overview change, while the separate red, green, blue and orange strip stays fixed under the `rekordbox-anlz-pwv5` source label.

![Mono computed waveform and separate synthetic PWV5 data](01-mono.png)

![Three-band computed waveform with the same PWV5 strip](02-three-band.png)

Pixel comparison of these 1356 × 848 captures, using half-open coordinates: at x=1006..1349, 19,985 pixels differed in y=530..670 (computed views), zero in y=722..815 (vendor label and strip). The focused `selecting_tracks_shows_catalog_waveform_style_eq_and_vendor_strip_separately` UI test also passed.
