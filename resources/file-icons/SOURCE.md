# File icon resource pack

Vendored from `material-icon-theme@5.41.0` (npm, MIT License — see `LICENSE`).

- Source: https://github.com/material-extensions/vscode-material-icon-theme
- `material.json` is a single-file bundle of the pack's manifest
  (`dist/material-icons.json`: `fileNames`, `fileExtensions`, `folderNames`,
  `folderNamesExpanded`, defaults) plus the SVG markup of every referenced icon
  from `icons/*.svg`, keyed by icon definition id.
- Rebuild: extract the npm tarball, inline `iconDefinitions[id].iconPath` SVGs
  into `icons[id]`, and keep the four mapping objects + defaults.
