# Upgrading Smudge

This page explains what to change in your app when a release breaks compatibility. For the full list of changes, see the [release notes](https://github.com/QaidVoid/smudge/releases).

## Next release

### `SplitExt` has collapse methods

`SplitExt` gained `collapse_first` and `collapse_second`. Calls through the trait are unchanged. A type of your own that implements `SplitExt` must implement both methods.

### Spacing builders accept theme tokens

Fixed arguments such as `padding(px(8.0))` and `gap(Size::new(8.0, 4.0))` are unchanged. For a closure passed to `padding` or `margin`, convert its result to `LengthValue`, for example `padding(move || px(inset.get()).into())`. For `gap` and `padding_xy`, return a `Spacing`, for example `gap(move || Size::new(8.0, row_gap.get()).into())`.

If you use an explicit `Value` instead of a closure, change `Value<Length>` to `Value<LengthValue>` for `padding` and `margin`, and `Value<Size>` to `Value<Spacing>` for `gap` and `padding_xy`. When writing `LayoutProps` directly, convert each padding or margin edge to `LengthValue`, for example `Edges::all(px(8.0).into())`. Convert a fixed `Size` assigned to `LayoutProps::gap` with `.into()`.
