# Credits

Vireo is a fork of Gunwale. This file thanks the people and projects whose work is part of this repository.

## Original project

- **Gunwale**, created by Hansolox80 and contributors: <https://github.com/Hansolox80/gunwale>
  - Author and maintainer: Hansolox80 (Rafael).
  - License: MIT. The original copyright notice is kept in [LICENSE](LICENSE).
  - Vireo is an independent fork. It is not affiliated with or endorsed by Gunwale or its maintainers. The Gunwale name and original artwork remain the work of their authors.

## Upstream contributors whose work is in this repository

- **itsvoltre** for PRs [#5](https://github.com/Hansolox80/gunwale/pull/5), [#6](https://github.com/Hansolox80/gunwale/pull/6), and [#7](https://github.com/Hansolox80/gunwale/pull/7): SmartScreen and download marking, screen share video and settings search, link previews, and links that open behind the page.
- **Nikhil Kumar (nikhil-s-archive)** for PR [#12](https://github.com/Hansolox80/gunwale/pull/12): hard reload, userscripts and styles, and the system window border.
- **ameeroz1995** for the IndexedDB setting ([issue #13](https://github.com/Hansolox80/gunwale/issues/13)) and Linux page animation work ([PR #15](https://github.com/Hansolox80/gunwale/pull/15)).
- **hashcubed** for Linux ARM64 build support ([PR #16](https://github.com/Hansolox80/gunwale/pull/16)).
- **madara896** for reading a site manifest when installing it as an app ([PR #47](https://github.com/Hansolox80/gunwale/pull/47)).
- **ItzKubass** for view page source ([PR #55](https://github.com/Hansolox80/gunwale/pull/55)), the private New Tab bookmarks row ([PR #63](https://github.com/Hansolox80/gunwale/pull/63)), and background tab audio ([PR #66](https://github.com/Hansolox80/gunwale/pull/66)). The view-source loading, address, session, and HTTPS-warning parts of PR #55, and the other two fixes, are included in this fork.
- **HARAJIT05** for Smooth mode animations ([PR #77](https://github.com/Hansolox80/gunwale/pull/77)), included in this fork.
- **Abhiruk (abhirukprashan)** for multiple virtual desktops on Windows ([PR #21](https://github.com/Hansolox80/gunwale/pull/21)), included in this fork.
- **Everyone who reported or tested issues in the Gunwale tracker**, including the reporters named below.

Git history keeps the original commit authors for all upstream work.

## Issue reporters for the included fixes

These fixes come from reports in the [Gunwale issue tracker](https://github.com/Hansolox80/gunwale/issues). Thank you to:

| Issue | Reporter |
| --- | --- |
| [#20](https://github.com/Hansolox80/gunwale/issues/20) Multiple virtual desktops | patrickfiolet |
| [#45](https://github.com/Hansolox80/gunwale/issues/45) Local network HTTP on macOS | rodrigotrevelin |
| [#54](https://github.com/Hansolox80/gunwale/issues/54) View page source error | DeadLyBro |
| [#57](https://github.com/Hansolox80/gunwale/issues/57) Private New Tab bookmarks row | FireDev0 |
| [#58](https://github.com/Hansolox80/gunwale/issues/58) Tab settings in vertical sidebar | FireDev0 |
| [#59](https://github.com/Hansolox80/gunwale/issues/59) Middle-click on sidebar tabs | FireDev0 |
| [#65](https://github.com/Hansolox80/gunwale/issues/65) Background playlist stops | ItzKubass |
| [#75](https://github.com/Hansolox80/gunwale/issues/75) No animations in Smooth mode | shahverdov |

All 52 issues in the tracker were reviewed. Large features such as profiles, bookmark folders, and proxy settings are not part of this fork. Smaller open reports such as window size restore (#85), recent-tab switching (#86), and sidebar label clipping (#78) are also not included. The macOS local HTTP change (#45) is not tested on macOS.

## Vireo fork work

The Vireo name and logo, the interface rebrand, unpacked extension support and Chrome Web Store extension installs on Windows, layout and motion polish, release files for Windows, Linux and macOS, the built-in updates from this repository, documentation, preview images, product film, and film sound were made for this fork.

## Product film and sound

- The 40-second film is at [docs/preview/vireo-film.mp4](docs/preview/vireo-film.mp4).
- The music bed and the whoosh and mouse click effects were generated for this film. The generators are [video-audio/make_bed.py](video-audio/make_bed.py) and [video-audio/make_whoosh_clicks.py](video-audio/make_whoosh_clicks.py).
- No third-party recordings are used in the film.

## Third-party components

Libraries, filter data, and other components with their own licenses are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## License

The project is under the [MIT License](LICENSE).
