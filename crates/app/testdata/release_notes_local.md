OpenConstructionDesign v9.0.0.

## Which file to download
| Your computer | File |
|---|---|
| **Windows 10 or 11**: the installer (start here) | `OpenConstructionDesign-9.0.0-windows-x64-setup.exe` |
| Windows 10 or 11, without installation: unzip, then run `ddc-app.exe` | `OpenConstructionDesign-v9.0.0-windows-x64.zip` |
| **Mac with an Apple chip** (M1, M2, M3 or later), beta | `OpenConstructionDesign-v9.0.0-macos-arm64-beta.dmg` |
| **Mac with an Intel processor**, beta | `OpenConstructionDesign-v9.0.0-macos-x64-beta.dmg` |
| **Linux**, ordinary PC (x64): unpack, then run `./ddc-app` | `OpenConstructionDesign-v9.0.0-linux-x64.tar.gz` |
| Linux on an ARM64 (aarch64) computer, beta | `OpenConstructionDesign-v9.0.0-linux-arm64-beta.tar.gz` |
| Mac with an Apple chip, plain archive instead of the `.dmg` | `OpenConstructionDesign-v9.0.0-macos-arm64-beta.tar.gz` |
| Mac with Intel, plain archive instead of the `.dmg` | `OpenConstructionDesign-v9.0.0-macos-x64-beta.tar.gz` |

To see which Mac you have: Apple menu > About This Mac. "Chip: Apple M..." is an Apple chip, "Processor: ... Intel" is Intel.
The web page [openconstructiondesign.com/download.html](https://openconstructiondesign.com/download.html) offers the same files.

## What you will see at the first start
The program is not code-signed yet, so Windows and macOS warn at the first start. Get the file only from this page or the website.
- **Windows:** the browser may ask whether to keep the download; keep it. Starting the file shows "Windows protected your PC" with an unknown publisher: choose **More info**, then **Run anyway**. This allows this one file; leave the protection of your computer switched on. If there is no **Run anyway** button (a work computer, or Smart App Control), Windows will not start unsigned programs there: use the [web editor](https://openconstructiondesign.com/demo/) instead. To update, close the program first, and any AI client that runs `ddc`.
- **Mac:** the beta is ad-hoc signed, not notarized. The release build checks the signature and starts the command-line tool on a Mac build machine; it does not open the window. Drag the app to Applications and open it. If it is blocked, choose **System Settings → Privacy & Security → Open Anyway**, or run `xattr -dr com.apple.quarantine /Applications/OpenConstructionDesign.app`.
- **Linux:** needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12 or later), an X11 or Wayland desktop and a graphics driver with Vulkan or OpenGL. If the window stays empty on Ubuntu: `sudo apt install mesa-vulkan-drivers`.
- **Linux AppImage:** where the files below include one ending in `.AppImage`, it is the Linux program in one file: `chmod +x` it, then start it. If it says that FUSE is missing, start it with `--appimage-extract-and-run`. The source of the libraries in its starter is the file ending in `-appimage-runtime-sources.tar.gz`.
- **Linux ARM64:** the beta is built by CI and was not tested on real ARM hardware yet. Please tell us how it runs on your device.

No account is needed. To check a download, compare its SHA-256 (shown beside each file below, and listed in `SHA256SUMS.txt`).

<!-- ocd-news 1
[de]
- Dächer: Schnellere Dächer.
- Wände: Bessere Wände.
[es]
- Cubiertas: Cubiertas más rápidas.
- Muros: Mejores muros.
-->

## What is new
- Roofs: Faster roofs.
- Walls: Better walls.
