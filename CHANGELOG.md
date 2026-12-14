# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.7](https://github.com/strawlab/less-avc/compare/0.1.6...0.1.7) - 2026-12-14

### Dependencies
- *(deps)* update h264-reader requirement from 0.9.0 to 0.10.0

## [0.1.6](https://github.com/strawlab/less-avc/compare/0.1.5...0.1.6) - 2026-12-06

### Added
- implement IntoIterator for InitialNalUnits
- implement core::error::Error without the std feature
- serialize NAL units into caller-provided buffers
- add LessEncoder::encode_annex_b_into for buffer reuse
- encode RGB888 losslessly as 4:4:4 with the identity matrix

### Changed
- use the 2024 edition and require rust 1.100

### Dependencies
- *(deps)* update dev-dependency h264-reader to 0.9
- *(deps)* update tiff requirement from 0.9.0 to 0.11.3

### Documentation
- list planned breaking changes for 0.2
- update planned breaking changes after caller-provided buffers
- plan Copy derives for NalRefIdc and NalUnitType in 0.2
- plan one input type and encoder options for 0.2

### Fixed
- build the backtrace feature on stable and apply strict lints
- *(sei)* encode payloadSize correctly at multiples of 255 (thanks pathscale/ps-less-avc)
- *(writer)* recover from encoding errors (thanks pathscale/ps-less-avc)
- reject frames that differ from the session or mix bit depths (thanks pathscale/ps-less-avc)
- reject widths and heights above 2^20 instead of overflowing
- pad by edge replication and accept buffers without padding
- alternate idr_pic_id between consecutive pictures
- signal the H.264 level that fits the frame size

### Other
- Merge pull request #4 from strawlab/dependabot/github_actions/release-plz/action-0.5.149

### Performance
- halve the NAL unit output allocation (thanks pathscale/ps-less-avc)

## [0.1.5] - 2023-08-29

### Fixed

- Fixed compilation of backtraces on recent nightly.
- Tests parse ffmpeg version "6.0" as "6.0.0".

## [0.1.4] - 2023-05-25

### Fixed

- Fixed a bug in which specification was not followed. Reported by @wrv.
  Specifically, "nal_ref_idc shall not be equal to 0 for NAL units with
  nal_unit_type equal to 5".

### Added

- `no_std` support
- implement `source()` method for `Error`

## [0.1.3] - 2023-03-30

### Added

- Added `NalUnit::to_nal_unit()` method to save "naked" NAL units without start
  prefix framing.

## [0.1.2] - 2022-11-20

### Added

- Use memchr crate for SIMD-accelerated searching and thus improve performance.
- Tests requiring ffmpeg will fail with an explicit error if ffmpeg is too old.
  (Version 5.1 or higher is required for high bit-depth data.)

## [0.1.1] - 2022-11-19

### Added

- Added crate metadata

## [0.1.0] - 2022-11-19

### Added

- Initial release

[0.1.5]: https://github.com/strawlab/less-avc/releases/tag/0.1.5
[0.1.4]: https://github.com/strawlab/less-avc/releases/tag/0.1.4
[0.1.3]: https://github.com/strawlab/less-avc/releases/tag/0.1.3
[0.1.2]: https://github.com/strawlab/less-avc/releases/tag/0.1.2
[0.1.1]: https://github.com/strawlab/less-avc/releases/tag/0.1.1
[0.1.0]: https://github.com/strawlab/less-avc/releases/tag/0.1.0
