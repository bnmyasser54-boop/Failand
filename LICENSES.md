# Licenses and third-party notices

Arwiland is distributed under the MIT License. The source is based on Arwiland
by Siti Arwiyah, S.Kom; see the upstream project for its original notices.

The portable ZIP includes the Arwiland executable and this notice file. It does
not include a YouTube API key, Aeri files, or any user-selected alert sound.

## Bundled/runtime dependencies

The Rust build uses crates from crates.io, including serde, serde_json, chrono,
chrono-tz, tiny-skia, flate2, image, sha1, base64, rand, windows, and winresource.
Their licenses are available in the Cargo dependency sources and package
metadata. Windows system APIs and the Windows Media Foundation/MCI components
are provided by Windows; their respective Microsoft license terms apply.

## Prayer calculation

The fixed-Cairo prayer implementation is a Rust port of the solar equations
from PrayTime 3.2 by Hamid Zarrabi-Zadeh, distributed under the MIT License.
PrayTime project: https://praytimes.org/ and
https://github.com/zarrabi/praytime. The calculation is an estimate, not an
official mosque timetable.

## Aeri protocol

The native WebSocket client implements the protocol documented by Aeri 0.5.2
at https://github.com/grapedjuice/aeri. Aeri itself is not bundled or modified.
You must install and configure Aeri separately to use its integration.

No third-party audio file is bundled. Local alert sounds remain on the user's
computer and are never uploaded by Arwiland.
