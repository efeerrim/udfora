# Synthetic Test Fixtures

All fixtures in Udfora are **100% synthetic** and programmatically generated with fictional placeholder names (e.g., *Örnek Davacı*, *Sentetik Mahkeme*).

**Zero real patient records, zero real legal filings, zero credentials, and zero personal information may ever be committed to this repository.**

## HEIC still images

The tiny HEVC fixtures were generated locally with Ubuntu's `heif-enc` 1.17.6 and its x265 encoder at quality 95. Their 96 × 64 canvas has a red rectangle at top left and a blue one at bottom right. `blocks.heic` uses a near-white background, `alpha.heic` a transparent one, `thumbnail.heic` adds a 48 × 32 thumbnail, and `collection.heic` stores two full photos. `rotated.heic` adds a 90° counterclockwise `irot` property to the primary item of `blocks.heic`. Independent libheif decoding confirmed the expected dimensions and sampled colors. The Rust tests read these files directly, with no external codec or encoder.
