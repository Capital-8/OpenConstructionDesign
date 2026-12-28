winget (schema 1.28) and Scoop manifests. Not submitted anywhere yet.

Per release, from the release's checksum file (no archive download needed):

    gh release download v2.1.3 -p SHA256SUMS.txt
    python packaging/winget/render.py 2.1.3 SHA256SUMS.txt

This writes `packaging/winget/<version>/` (for a pull request to microsoft/winget-pkgs) and
`packaging/scoop/openconstructiondesign.json` (for a Scoop bucket). Check with
`winget validate` and a Scoop install before submitting. The installer is unsigned, so users may
see a SmartScreen prompt.
