# Third-party notices

Parts of `anyfiles_font` port the following projects to Rust, so that
the results are the same as the results of these projects. The paths are in
`crates/anyfiles_font`.

## fontkit

The map from Apple feature types and selectors of the `morx` table to
OpenType feature tags (`aat_feature` in `src/layout.rs`) is the inverse of
`OTMapping` in `src/aat/AATFeatureMap.js` of fontkit 3.0.0
(<https://github.com/foliojs/fontkit>, tag `v3.0.0`, commit
`6a36e349490e451ab0da98f08114b4169544c488`). The script fallback and the
`kern` feature of the feature summary (`features` in `src/layout.rs`) follow
`DEFAULT_SCRIPTS` of `src/opentype/OTProcessor.js` and `getAvailableFeatures`
of `src/layout/LayoutEngine.js` of the same release. License: MIT.

```text
MIT License

Copyright (c) 2014-present Devon Govett

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
