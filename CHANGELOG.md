# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 0.1.6 - unreleased

### Changed

- Require rust 1.100 and use the 2024 edition.
- Image planes need to hold only the visible image: rows no longer need to
  be padded to whole macroblocks (16 luma, 8 chroma samples) and the last row
  may end right after its last visible sample. Padded buffers are still
  accepted. The padding is encoded by replicating the last visible column and
  row instead of being copied from the caller's buffer.

### Added

- `Error` implements `core::error::Error`, also without the `std` feature.
- `Debug` implementations for all public types.
- `LessEncoder::MAX_DIMENSION` (2^20 pixels): larger widths or heights are
  rejected with `Error::UnsupportedImageSize`.
- `NalUnit::write_annex_b` and `NalUnit::write_nal_unit` append to a
  caller-provided `Vec<u8>`, with `NalUnit::max_annex_b_len` and
  `NalUnit::max_nal_unit_len` giving the space needed. A buffer with that much
  spare capacity is reused without allocating, and callers that must not abort
  on allocation failure can reserve it with `Vec::try_reserve`.
- `LessEncoder::encode_annex_b_into` encodes a frame and appends it to a
  caller-provided `Vec<u8>`, reusing its intermediate buffer; with an output
  buffer of `LessEncoder::max_annex_b_len` spare capacity, encoding does not
  allocate after the first frame. `H264Writer` uses it, so writing a frame no
  longer allocates either.

### Fixed

- SEI messages whose payload size is a multiple of 255 were encoded with a
  wrong `payloadSize` (H.264 7.3.2.3.1), so decoders misparsed them. Found by
  pathscale/ps-less-avc, whose review of this crate also prompted several
  other fixes below.
- `H264Writer` became unusable after any error, even one caused by a frame
  that could not be encoded, and `into_inner` then panicked. Now encoding
  errors leave the writer usable and write nothing; only a failed write to the
  sink makes it unusable (`Error::InconsistentState`), and `into_inner` always
  returns the sink.
- `LessEncoder::encode` accepted frames whose size or format differed from
  the first frame: it panicked or, in release builds, silently encoded a crop.
  It now returns `Error::DataShapeProblem`.
- Color images whose planes had different bit depths were encoded into a
  corrupt stream in release builds (and panicked in debug builds). They are now
  rejected with `Error::DataShapeProblem`.
- Widths or heights near `u32::MAX` overflowed during size computations
  (panicking, or wrapping in release builds).
- Whatever the caller's buffers held beyond the visible image was copied into
  the stream (hidden only by the SPS cropping), which could leak data.
- A zero width or height panicked; it is now `Error::DataShapeProblem`.
- A buffer whose last row was shorter than the stride panicked.
- Serializing a NAL unit allocated about three times the RBSP size, and the
  returned `Vec` kept that capacity. 1.5 times is enough (H.264 7.4.1).
- Every picture had `idr_pic_id` 0. Consecutive IDR pictures must differ in
  it (H.264 7.4.3), and for these streams it is the only slice header field
  that marks the start of a new picture (7.4.1.2.4). It now alternates between
  0 and 1.
- The SPS always signalled level 1, which allows at most 99 macroblocks
  (176x144). It now signals the lowest level whose frame size limits fit
  (H.264 Table A-1, A.3.1), or level 6.2 for frames larger than any level
  allows. Frame rate and bit rate limits are not considered.
- The `backtrace` feature builds on stable rust and enables `std`.
- Out-of-range Exp-Golomb values panic in release builds instead of silently
  producing a wrong codeword.
- Documentation of `NalUnit::to_nal_unit` (the NAL unit header is included).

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
