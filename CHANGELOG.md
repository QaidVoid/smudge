
## [0.7.0](https://github.com/QaidVoid/smudge/compare/v0.6.0...v0.7.0) - 2026-12-19

### ⛰️  Features

- *(core)* [**breaking**] Inherit text styles through the cascade - ([d47b0b3](https://github.com/QaidVoid/smudge/commit/d47b0b36e415468e8cca3971ac7ba0d60687f181))
- *(core)* [**breaking**] Scope theme tokens through stylesheets - ([a5b86de](https://github.com/QaidVoid/smudge/commit/a5b86de7865d1a9abcd6821611acd6af478b717b))
- *(core)* [**breaking**] Expose dropped files on desktop and web - ([8530eff](https://github.com/QaidVoid/smudge/commit/8530eff859d2097412529e05b0091ec09d4ad6db))
- *(core)* Cascade registered stylesheets - ([01adc8d](https://github.com/QaidVoid/smudge/commit/01adc8d1a9586635a831a5a0b7a2de7288643630))
- *(core)* [**breaking**] Track authored style properties - ([dabb7be](https://github.com/QaidVoid/smudge/commit/dabb7be8ce4aab4ca21cb076bcfdff604a261b47))
- *(core)* Parse bounded stylesheets - ([f14f991](https://github.com/QaidVoid/smudge/commit/f14f991859d1b81ff2883f3ba4206a6393374b4c))
- *(devtools)* Explain stylesheet provenance - ([f7921ac](https://github.com/QaidVoid/smudge/commit/f7921ac967f1449ff08c7d96df52e72f90398be6))
- *(gpu)* Paint and cache color glyphs - ([6e78f47](https://github.com/QaidVoid/smudge/commit/6e78f475c406c03c5887be6cb594c1219ef97bdd))
- *(layout)* [**breaking**] Support logical edges, popups, and dock rows - ([18b07af](https://github.com/QaidVoid/smudge/commit/18b07afe3eaae89024f61d2366b51e2a2f1acd62))
- *(platform)* Show Wayland file paths during drag hover - ([4d69e57](https://github.com/QaidVoid/smudge/commit/4d69e57d07d7cbf806224d87a812c7b36a2a95e4))
- *(platform)* Load and reload desktop themes - ([ec0a44c](https://github.com/QaidVoid/smudge/commit/ec0a44c87812bfefa914027e4b634fbfcd8354aa))
- *(platform)* Share Wayland clipboard and drag data devices - ([744e78f](https://github.com/QaidVoid/smudge/commit/744e78f683f544fc0e466faf0f51a125df90044d))
- *(text)* Make rich-text links keyboard focus stops - ([9e9f375](https://github.com/QaidVoid/smudge/commit/9e9f375dffe658fca50a2e65ccab88ca15e3eebe))
- *(text)* [**breaking**] Route accessibility editing and caret actions - ([301c474](https://github.com/QaidVoid/smudge/commit/301c474021f39d54cb39399bc2c56bf5d6989c07))
- *(text)* Style painted parts with pseudo-elements - ([243b8e8](https://github.com/QaidVoid/smudge/commit/243b8e8a78370478320aa741174b59bc75f3846e))
- *(text)* Report missing and unknown font registrations - ([1d3dd20](https://github.com/QaidVoid/smudge/commit/1d3dd20d21ebdef8f3e397fcccf6336713c8e303))
- *(text)* Render monochrome bitmap strikes - ([85d85c3](https://github.com/QaidVoid/smudge/commit/85d85c310ad14544ef712f87ec56e91cb69064f5))
- *(text)* Fade color glyphs with text opacity - ([9e42997](https://github.com/QaidVoid/smudge/commit/9e429971ecd95b5d2af4b15692db9cb7c402d9a3))
- *(text)* [**breaking**] Draw italic text with a variable slant axis - ([f171b92](https://github.com/QaidVoid/smudge/commit/f171b924a67507f5ff1ca9587fe086e173ebe6fa))
- *(text)* Theme text and Markdown through default sheets - ([3a6ec09](https://github.com/QaidVoid/smudge/commit/3a6ec0949732ab8e074fadcc2918df180636d445))
- *(theme)* Add theming reference and examples - ([a96444b](https://github.com/QaidVoid/smudge/commit/a96444b90db1f07be0ded559272aa3bd392c9d2f))
- *(theme)* Follow system accent and contrast preferences - ([8808c6f](https://github.com/QaidVoid/smudge/commit/8808c6f6b8e6f3c56faeef9ac84924e049126788))
- *(widgets)* Theme controls with default stylesheets - ([d6c563b](https://github.com/QaidVoid/smudge/commit/d6c563b97d03ea0d31fa854f312847a6f22801f4))
- *(widgets)* Theme data widgets and reuse CPU surfaces - ([80e684b](https://github.com/QaidVoid/smudge/commit/80e684b857b6157cad9831bbe088805e6adcc71b))

### 🐛 Bug Fixes

- *(a11y)* Refresh child lists when bound roles change - ([82b4dba](https://github.com/QaidVoid/smudge/commit/82b4dba529f24cfe2e3708d9712150857823203b))
- *(a11y)* Retain announcements in posting order - ([e43ba95](https://github.com/QaidVoid/smudge/commit/e43ba95d6c22b743eb588fa6fd97b69ed4220692))
- *(a11y)* Keep root visibility and modal lookup in sync - ([b2693f1](https://github.com/QaidVoid/smudge/commit/b2693f14662b6c8d2a07db580596689480a705db))
- *(bench)* Distinguish raster area from application damage - ([365d046](https://github.com/QaidVoid/smudge/commit/365d0467def24bed1aaf4a5cb7a972174f41bf61))
- *(bench)* Match window samples to scripted frames - ([147b79d](https://github.com/QaidVoid/smudge/commit/147b79ddd1df1748cd280dd4f9e2adb16dd42249))
- *(core)* Resolve app services from one owner - ([ad3bdbd](https://github.com/QaidVoid/smudge/commit/ad3bdbd4d915ca4a571324176cc25da50cdac761))
- *(core)* Bound pending cleanup and effect queues - ([cc4c6c3](https://github.com/QaidVoid/smudge/commit/cc4c6c35f3457a0f106a9ab33074315a594bd36c))
- *(core)* Retire completed channel cleanup state - ([676a0d2](https://github.com/QaidVoid/smudge/commit/676a0d2e4c0ead71d4006d248d8fa3f4ee223501))
- *(core)* Finish owner teardown after callback dispatch - ([926785a](https://github.com/QaidVoid/smudge/commit/926785ad3f6e802b331cde282b38631d12156037))
- *(core)* Release abandoned structural update queues - ([ff457a6](https://github.com/QaidVoid/smudge/commit/ff457a60abb0478fd0a36c8dcd446e59f0ef7a69))
- *(core)* Isolate app wake and teardown lifetimes - ([36a3514](https://github.com/QaidVoid/smudge/commit/36a35141521dd784fc982b61200144a029195dcd))
- *(core)* [**breaking**] Stop observers before owner cleanup callbacks - ([8f6d024](https://github.com/QaidVoid/smudge/commit/8f6d0246f2c5fe958ce52e9555f0022519872f54))
- *(core)* Recover queued effects after memo unwinding - ([f64ebb6](https://github.com/QaidVoid/smudge/commit/f64ebb6e0b5a686b4725dc3cb58404f98f3c643b))
- *(core)* Enforce viewport bounds on the first root layout - ([08a543f](https://github.com/QaidVoid/smudge/commit/08a543f2d8e58e371890dc263e9c1ca11f1bf799))
- *(core)* Reject direct input under withdrawn ancestors - ([3565b62](https://github.com/QaidVoid/smudge/commit/3565b627d4b1d4006025a1f3b1e41fbbda78ef38))
- *(core)* Refresh hovered ancestors on disabled changes - ([d7c7b88](https://github.com/QaidVoid/smudge/commit/d7c7b887f4447f01fbf5106a04953f4e01b704de))
- *(core)* Compose child styling across insertions - ([6d9ab7b](https://github.com/QaidVoid/smudge/commit/6d9ab7be85e27578bba65ec1518760a0a17f67d0))
- *(core)* Let dropped channel values observe closure safely - ([e2c89c4](https://github.com/QaidVoid/smudge/commit/e2c89c49c91935cb7cc10648df720df9371b477f))
- *(cpu)* Bound glyph mask promotions - ([6ce8ca1](https://github.com/QaidVoid/smudge/commit/6ce8ca1b1bc3fdbd218aaac84a136766684e5c29))
- *(devtools)* Separate inspector effects from app flush costs - ([d0a458a](https://github.com/QaidVoid/smudge/commit/d0a458ab22d18a6686c92b758e13140b27dfbcd1))
- *(dock)* Reveal selected tabs in the first frame - ([93e277e](https://github.com/QaidVoid/smudge/commit/93e277ee66f3b94f892a498d5e638540229b3813))
- *(gpu)* Keep empty rectangles and clips empty - ([736cee6](https://github.com/QaidVoid/smudge/commit/736cee6d71c22db545047e05f613efd93918d70e))
- *(gpu)* Avoid duplicate rounded image edge coverage - ([ab29434](https://github.com/QaidVoid/smudge/commit/ab29434e5db487966a4bd148ed695dd9f88dd986))
- *(gpu)* Preserve fractional coverage inside opacity groups - ([368b8a9](https://github.com/QaidVoid/smudge/commit/368b8a90fae8df940dbc352a9b9eb4db8b29b350))
- *(gpu)* Bound promoted color glyph cache entries - ([df57829](https://github.com/QaidVoid/smudge/commit/df57829efd894fd117d728f60eed97c34cd1df89))
- *(image)* Resume conditional animation after skipped ticks - ([f572721](https://github.com/QaidVoid/smudge/commit/f572721996b60db3d9270f4712ab46eb899df61a))
- *(image)* Validate file loads through the same handle - ([e813c8e](https://github.com/QaidVoid/smudge/commit/e813c8e6f643df60380b63e0cc8e13003b69830f))
- *(markdown)* Resolve footnotes for each view mode - ([a238413](https://github.com/QaidVoid/smudge/commit/a2384132cb163f40ada1e9b565e3897462d1a5c8))
- *(markdown)* Keep wide tables and code from widening a parent - ([b42a2c8](https://github.com/QaidVoid/smudge/commit/b42a2c82618efb8f376848569f873dd5eda151cd))
- *(platform)* Deliver semantic focus without pixel changes - ([e633147](https://github.com/QaidVoid/smudge/commit/e633147ebace9e51748c682e555acb58cfe46b2c))
- *(text)* Settle caret geometry before painting - ([bd6567a](https://github.com/QaidVoid/smudge/commit/bd6567ac3e82c7ce1203d7c9a37846ba0e383a75))
- *(text)* Reveal keyboard selections in virtual rows - ([8bcf1d9](https://github.com/QaidVoid/smudge/commit/8bcf1d93bc9fe798a00d2b4ae4dff82446d2b936))
- *(text)* Find truncation dots through font fallback - ([2884740](https://github.com/QaidVoid/smudge/commit/2884740d9dcfc4fac443d40d3e364f59fa8f2732))
- *(web)* Require accepted transfer before deleting cut text - ([3206f21](https://github.com/QaidVoid/smudge/commit/3206f218b37b102946a47ceb8c2bf3b7435ea46c))
- *(widgets)* Navigate tables in the current keyed order - ([a34bc58](https://github.com/QaidVoid/smudge/commit/a34bc587d97d97aa3c2fbf7837f1d95479cec74d))
- *(widgets)* Restore partial table column widths - ([a03e982](https://github.com/QaidVoid/smudge/commit/a03e982a859b656a714ef712079dfbaf02450dde))

### 📚 Documentation

- Clarify file read ownership and retain implementation rationale - ([fb4c734](https://github.com/QaidVoid/smudge/commit/fb4c734249e1b3c08c13abe6b5742e463c1f290e))

### 🧪 Testing

- *(core)* Cover discarded rows on early remount - ([d1ffd76](https://github.com/QaidVoid/smudge/commit/d1ffd76ce6f839cbe12814bdab6ec447d53c427e))

## [0.6.0](https://github.com/QaidVoid/smudge/compare/v0.5.0...v0.6.0) - 2026-12-09

### ⛰️  Features

- *(core)* Let a node hear where layout puts it - ([475f416](https://github.com/QaidVoid/smudge/commit/475f416657a7bd52614fe96d0c13928395d80ccc))
- *(examples)* Add a widget gallery - ([f1fcda8](https://github.com/QaidVoid/smudge/commit/f1fcda8a48cda85c8111127963135677117fd7a3))
- *(text)* Align a line within its field - ([77310ce](https://github.com/QaidVoid/smudge/commit/77310ce39a62d5ea23db43fb89cf73c0541f1c80))
- *(text)* Show the text cursor over selection scopes - ([17b8096](https://github.com/QaidVoid/smudge/commit/17b80960afbe29038fe4779356f131bdc9142e4c))
- *(theme)* [**breaking**] Add spacing tokens - ([891d4a9](https://github.com/QaidVoid/smudge/commit/891d4a99f76eafd3ea6700fe5e6a522f23da4298))
- *(widgets)* [**breaking**] Let split panes collapse - ([fb17d54](https://github.com/QaidVoid/smudge/commit/fb17d543e14d6190e7afdc2938b2766f082669fa))

### 🐛 Bug Fixes

- *(core)* Drop hoisted links to a recreated layout node - ([4d00633](https://github.com/QaidVoid/smudge/commit/4d00633f56f4445780fbc62e683e4480c6f0f572))
- *(core)* Measure a widget again at its laid out width - ([16524fa](https://github.com/QaidVoid/smudge/commit/16524fad4cfa42cf939dc575d5471be0e4796d3f))
- *(examples)* Isolate gallery controls and style buttons - ([b2f5c2d](https://github.com/QaidVoid/smudge/commit/b2f5c2de41d234b5a7f39c41e80ef7f1e9261b3d))
- *(platform)* Stop spinning while an animating window waits - ([0e7e014](https://github.com/QaidVoid/smudge/commit/0e7e0147f24aa2778f9ee1f803d5493c2b3e0928))
- *(widgets)* Hand a removed anchor to the next kept row - ([74cd826](https://github.com/QaidVoid/smudge/commit/74cd826ad1149bec936838f79eca2b4d0a955c83))

### ⚡ Performance

- *(cpu)* Free layer buffers a frame no longer uses - ([48f0545](https://github.com/QaidVoid/smudge/commit/48f0545c540396da52bd8c7f2bd9e958be9bcbb8))

## [0.5.0](https://github.com/QaidVoid/smudge/compare/v0.4.0...v0.5.0) - 2026-12-06

### ⛰️  Features

- *(api)* Shorten window setup and layout examples - ([26fd519](https://github.com/QaidVoid/smudge/commit/26fd51962fc624d314e13f2a8b9087d1516717ad))
- *(core)* [**breaking**] Tint an image with one color - ([813ad33](https://github.com/QaidVoid/smudge/commit/813ad3371b9a137945b9fb241c8b91fb8e17d9b8))
- *(core)* [**breaking**] Dash an element's border - ([f4ac92e](https://github.com/QaidVoid/smudge/commit/f4ac92e6a12a188733ab6ce0a14ccb107cc6cf72))
- *(core)* [**breaking**] Cast layered shadows from an element - ([7c1a600](https://github.com/QaidVoid/smudge/commit/7c1a6002c4b73ac7542e50fbc0c11e46a1e62849))
- *(core)* Clip children to rounded corners - ([718d623](https://github.com/QaidVoid/smudge/commit/718d623be132bce02a71b684f478e31e544ddeef))
- *(core)* Create an owner outside the current one - ([c94dc82](https://github.com/QaidVoid/smudge/commit/c94dc82cffd057d1a09face6598bbae655ef63d2))
- *(core)* Open a tooltip below a rectangle of its node - ([95ac9ef](https://github.com/QaidVoid/smudge/commit/95ac9ef6037cff47541ecbceb21620a5ddedb40c))
- *(core)* Let an ancestor hear a key before the focused node - ([8f03e89](https://github.com/QaidVoid/smudge/commit/8f03e8960dab4e7b619c63f55e88b79fd1c46a4f))
- *(core)* Let an app drop the keyboard focus - ([57cdca7](https://github.com/QaidVoid/smudge/commit/57cdca79af41f1429092bd0f7937affdab0010b7))
- *(core)* Open an overlay at its trigger's end edge - ([a2d6843](https://github.com/QaidVoid/smudge/commit/a2d6843733bd3b3b263cae045c9557cdc5b19ff0))
- *(core)* [**breaking**] Align block children and count sizing queries - ([fdfc1d0](https://github.com/QaidVoid/smudge/commit/fdfc1d0b76a7d91ba8160c3ded996ebf5cf5ad9f))
- *(core)* Add per-edge padding builder - ([3a65cb1](https://github.com/QaidVoid/smudge/commit/3a65cb13c3c36ac9ec4566abd1d7b668e0bf6929))
- *(core)* Add Color::hsl and Color::hsla - ([3080534](https://github.com/QaidVoid/smudge/commit/3080534cddfc6d6734b03bd88da007ae980cb51c))
- *(core)* Preserve mounted content across slot moves - ([1a0279b](https://github.com/QaidVoid/smudge/commit/1a0279b47ddbcb20967552e364b4b258eef09485))
- *(core)* Drag and drop between elements of one app - ([8147d0b](https://github.com/QaidVoid/smudge/commit/8147d0b6193a9ff8351241c236d05ab60c5010ec))
- *(core)* Draw overlays in layers for dialogs and toasts - ([3fbc4e8](https://github.com/QaidVoid/smudge/commit/3fbc4e89a36b20ee5434030386ee2e66eb5ab18b))
- *(core,test)* Add file drop events - ([905f754](https://github.com/QaidVoid/smudge/commit/905f75469eb7eb69bed5eb47a886e9234b536fbe))
- *(core,widgets)* [**breaking**] Sort and select in tables - ([9dd0d80](https://github.com/QaidVoid/smudge/commit/9dd0d80ed2fc08b4f414472f36e677641fb1f6ce))
- *(core,widgets)* [**breaking**] Add tables - ([d38c9ba](https://github.com/QaidVoid/smudge/commit/d38c9bad1e299b32764122f8c72c0feac9e8184a))
- *(core,widgets)* [**breaking**] Add grid layout - ([573ef42](https://github.com/QaidVoid/smudge/commit/573ef424d227ea1513970103cd3b3dc2ffed8bae))
- *(core,widgets)* Paint the chosen tree and table rows - ([319ed17](https://github.com/QaidVoid/smudge/commit/319ed1771d34b7930e7e247ad706dfcd9e987139))
- *(core,widgets)* Pace progress motion from animation state - ([d2dedb6](https://github.com/QaidVoid/smudge/commit/d2dedb6e8f2df2183ce9cac0d1c3b551ed37ce88))
- *(cpu)* Draw color glyphs and guard their tables - ([ac696fc](https://github.com/QaidVoid/smudge/commit/ac696fc9666fb82986518775d6936fa2bb5444f8))
- *(examples)* Add data views examples - ([e01085f](https://github.com/QaidVoid/smudge/commit/e01085f6376be8974f9859fdf6555b5fb7f1c267))
- *(examples)* Show a separator and hyperlink in the form - ([7542848](https://github.com/QaidVoid/smudge/commit/75428488ae64ac735f160b14f9a1054fc94a952c))
- *(image)* Decode WebP and ICO - ([a241910](https://github.com/QaidVoid/smudge/commit/a241910c7a0024a183836b3316241c81683e6014))
- *(image)* Load SVG from bytes - ([e21f374](https://github.com/QaidVoid/smudge/commit/e21f3748689bb30b966dc56e6ac07c6d90976c8a))
- *(image)* Rasterize SVG files at the window scale - ([e6050e2](https://github.com/QaidVoid/smudge/commit/e6050e290ddadd80dba0f84392b57226a6e55101))
- *(image)* Load image files and bytes asynchronously - ([dc4f950](https://github.com/QaidVoid/smudge/commit/dc4f950179042724e9435d1a2d5f07c626b2e3f6))
- *(image)* Add opt-in previews for large images - ([8c27899](https://github.com/QaidVoid/smudge/commit/8c278995dc75cb839010173a0f9ef244d53325cc))
- *(image)* Play animated GIFs in mounted widgets - ([e5cbe3a](https://github.com/QaidVoid/smudge/commit/e5cbe3ad00a20e1427416e5cd95b146db159cdce))
- *(image)* Cache decoded images per application - ([f12a4a3](https://github.com/QaidVoid/smudge/commit/f12a4a3fb5f80b44d9c775cf18fff4c3478440f3))
- *(image)* Play animated PNG and WebP - ([2513117](https://github.com/QaidVoid/smudge/commit/25131173939e6bf126ec0701d2e576e0271fca41))
- *(image)* Render SVG on the web - ([49e3512](https://github.com/QaidVoid/smudge/commit/49e35123c6a6f6d25fb0dd9cb92befcaf81b2d2c))
- *(layout)* Inherit right-to-left writing direction - ([10e6abe](https://github.com/QaidVoid/smudge/commit/10e6abe62681ffc55f25af44f434e1b248b347ee))
- *(markdown)* Highlight code and virtualize source views - ([7325b8b](https://github.com/QaidVoid/smudge/commit/7325b8bf59fb5c5324853d6a787b0d7a6ac7faca))
- *(markdown)* Resolve standalone images - ([a479b00](https://github.com/QaidVoid/smudge/commit/a479b009cad837afed0b516206acea519122400b))
- *(markdown)* Add virtualized unified diff views - ([f2e740d](https://github.com/QaidVoid/smudge/commit/f2e740d8efb49099ee309a12355be41d25da59bd))
- *(markdown)* Render footnotes and opt-in math - ([5b7cde8](https://github.com/QaidVoid/smudge/commit/5b7cde882fd4acbf269e6841c0ef5e5c9cfc7698))
- *(markdown)* Let an app style code by grammar scope - ([15a8301](https://github.com/QaidVoid/smudge/commit/15a8301c013eef8ec2143436364ba6e3449c2ea0))
- *(markdown)* Let an app supply its code grammars - ([12017b0](https://github.com/QaidVoid/smudge/commit/12017b02fabfd7134567aff26505edb7659620bb))
- *(markdown)* Size table columns by their content - ([0d401ca](https://github.com/QaidVoid/smudge/commit/0d401ca78044ed954fd96955242628b58f4e715f))
- *(markdown)* Show a code block's language and a copy button - ([e84b337](https://github.com/QaidVoid/smudge/commit/e84b337a190a2d463b67f070bebc9b1f3d3dd887))
- *(markdown)* Render a document as a plain column of blocks - ([5fbb77b](https://github.com/QaidVoid/smudge/commit/5fbb77b9b71f5e0af3ff61386e382b2f1a6bd5a0))
- *(markdown)* Render task lists, strikethrough and aligned tables - ([2b9b69e](https://github.com/QaidVoid/smudge/commit/2b9b69ec84962daa9b87463b832fb7595c253acd))
- *(markdown)* Scroll long lines of code sideways - ([eb62cdb](https://github.com/QaidVoid/smudge/commit/eb62cdb6e5d9d7c50fc2891ee80ec414564fbf2f))
- *(platform)* [**breaking**] Expose and restore window geometry - ([6936bbc](https://github.com/QaidVoid/smudge/commit/6936bbc18242dd4056eef46f3479ff6229e48353))
- *(platform)* Copy to the web clipboard from a button - ([36e8d77](https://github.com/QaidVoid/smudge/commit/36e8d77b2611c6168391636fc77cface3f545686))
- *(platform)* [**breaking**] Draw into a canvas the page already has - ([07c3c40](https://github.com/QaidVoid/smudge/commit/07c3c4075bf6983a363b3ab299907f4dee17d050))
- *(platform)* Hold the first frame for the color scheme - ([19a37dc](https://github.com/QaidVoid/smudge/commit/19a37dcb7a0ba71f1a960072d6cf501fe164da01))
- *(platform)* Receive file drops from the window system - ([36c22ab](https://github.com/QaidVoid/smudge/commit/36c22ab8f593f36c1dfd30f20b7d45478a285912))
- *(prelude)* Export widget return types and extensions - ([028a1e5](https://github.com/QaidVoid/smudge/commit/028a1e5c73e600c9da0f455b5d02fd5880f41f1f))
- *(smudge)* File picker and drop zone example with rfd - ([fab02b9](https://github.com/QaidVoid/smudge/commit/fab02b9b22fd00c4247c855cdef1a5f92c11897d))
- *(text)* [**breaking**] Honor inherited right-to-left writing direction - ([72b6e6e](https://github.com/QaidVoid/smudge/commit/72b6e6e31f34706bbf62e4fa32cce7db6b419cb3))
- *(text)* [**breaking**] Add password fields - ([f3807a2](https://github.com/QaidVoid/smudge/commit/f3807a2fb22c06dc6beb772452d32f90182d9c13))
- *(text)* Select through pressable rows - ([4335d49](https://github.com/QaidVoid/smudge/commit/4335d492828e62a654440cea25e05d67fb89f5f9))
- *(text)* Grow a selection scope's keys without indexing them again - ([a5de9d9](https://github.com/QaidVoid/smudge/commit/a5de9d9c9f69799ca593764aadfeed85a65d85d4))
- *(text)* [**breaking**] Show images inside a line of rich text and prose - ([cd3cb22](https://github.com/QaidVoid/smudge/commit/cd3cb22092484f703c1f990638464baaed6c1866))
- *(text)* [**breaking**] Size a span and show a link's hint in a tooltip - ([40b189d](https://github.com/QaidVoid/smudge/commit/40b189d69c13260b229ffc35b89d4fbb9e9ef129))
- *(text)* Keep editor text in a rope - ([fd8a6c8](https://github.com/QaidVoid/smudge/commit/fd8a6c85354ad9950354fce601986e02ce730fbf))
- *(text)* [**breaking**] Give rich text spans backgrounds and strikethrough - ([82ef2fd](https://github.com/QaidVoid/smudge/commit/82ef2fd004ea3f9c76da8facadab0929aa93dde7))
- *(text)* [**breaking**] Set the caret and color ranges of a text area - ([0161dfc](https://github.com/QaidVoid/smudge/commit/0161dfc052d3e8d8445abed06d35567d3350be3b))
- *(text)* [**breaking**] Let an app take a field's keys first - ([868adb6](https://github.com/QaidVoid/smudge/commit/868adb69cf83666a3584a7d3e8eb514d08cc73e8))
- *(text)* Add ellipses to right-to-left labels - ([07c57cc](https://github.com/QaidVoid/smudge/commit/07c57cc6de4d0eef6f2af342119428795338db70))
- *(text)* Hold a press back for another widget - ([d4d6405](https://github.com/QaidVoid/smudge/commit/d4d6405032811c910a03d9e0de16e4d4ec9b920b))
- *(web)* Support browser clipboard events - ([5efa545](https://github.com/QaidVoid/smudge/commit/5efa545ced46893fe1c480be34519487c506aa00))
- *(web)* Follow the browser color scheme - ([e9ad35f](https://github.com/QaidVoid/smudge/commit/e9ad35f487f7cbf68d863507d10bebe1cdc7dfcb))
- *(widgets)* Animate a canvas and draw images and styled text in it - ([d9a1a20](https://github.com/QaidVoid/smudge/commit/d9a1a20d2f6f4383681b939d27d29a5ad464a0b3))
- *(widgets)* Reveal a requested row of a keyed list - ([ad59d25](https://github.com/QaidVoid/smudge/commit/ad59d2571174a17657c3ecf55d2af0e06ac4906f))
- *(widgets)* Add toasts of a kind - ([505ad95](https://github.com/QaidVoid/smudge/commit/505ad951f3b7385683c5b6d903f92a2b7ac4438d))
- *(widgets)* Add form fields with validation messages - ([9709feb](https://github.com/QaidVoid/smudge/commit/9709feb7f6d72d8ebd9b8f4896ffd64cdefaec23))
- *(widgets)* Save and restore dock layouts - ([1f208c9](https://github.com/QaidVoid/smudge/commit/1f208c9cb87c5aa24c50a4079389a6af7ca4e46d))
- *(widgets)* Add tree views - ([0ecf61d](https://github.com/QaidVoid/smudge/commit/0ecf61d72b15dc18af6b073becf49db78828c066))
- *(widgets)* Add collapsible sections - ([c2ed053](https://github.com/QaidVoid/smudge/commit/c2ed0530892597e8cb59784751fd16fb846bc6d0))
- *(widgets)* Add a color picker - ([c25dd2d](https://github.com/QaidVoid/smudge/commit/c25dd2d7438c8192b02bc1f528479405f07adc44))
- *(widgets)* Add separator and hyperlink controls - ([33916f0](https://github.com/QaidVoid/smudge/commit/33916f0b8945c258e4b169045634eb8df12e8149))
- *(widgets)* Add radio groups - ([79ac8a2](https://github.com/QaidVoid/smudge/commit/79ac8a2cbcbf550e5288aca99157e426bb992eab))
- *(widgets)* Add toasts - ([748c389](https://github.com/QaidVoid/smudge/commit/748c3893410aac383a8d4bc2a6f4bba690b905f3))
- *(widgets)* Add modal dialogs - ([94bf1e0](https://github.com/QaidVoid/smudge/commit/94bf1e084ecad88ca1bf90a92f74ef405bf46f05))
- *(widgets)* Give toasts an action, a press and a corner - ([79d6f94](https://github.com/QaidVoid/smudge/commit/79d6f94f588e54f1e99a56d7d5d2bc9dc2e5ba28))
- *(widgets)* Mirror scrolling and control navigation - ([225e818](https://github.com/QaidVoid/smudge/commit/225e81850bf5c9362843c9d777476913d6d2be32))
- *(widgets)* Add floating dock panels - ([9b478c2](https://github.com/QaidVoid/smudge/commit/9b478c265448586d50650882d445f18271f80945))
- *(widgets)* Add keyboard controls for docking - ([a58fdd1](https://github.com/QaidVoid/smudge/commit/a58fdd1915dff9ea0cb9b1794f2b1c7a4c0c3bef))
- *(widgets)* Dock panels by dragging tabs - ([a914fae](https://github.com/QaidVoid/smudge/commit/a914fae12634abc99ded8475d8e06e50d38633a6))
- *(widgets)* [**breaking**] Drag a number field's number - ([0304671](https://github.com/QaidVoid/smudge/commit/0304671eff720ae3df1aad5cd51db339285a2894))
- *(widgets)* [**breaking**] Scroll content wider than the view - ([2b4023c](https://github.com/QaidVoid/smudge/commit/2b4023c6afdb982f38398a51f6fcb24106ac61fb))
- *(widgets)* Add range sliders - ([721aff0](https://github.com/QaidVoid/smudge/commit/721aff030846d238777ca6956d52dceb91411435))
- *(widgets)* Read and seek a keyed list's scroll - ([0e9cb99](https://github.com/QaidVoid/smudge/commit/0e9cb99e15943321e1eb3bd18e4602d9637b655f))
- *(widgets)* Add a retained docking workspace - ([725dd54](https://github.com/QaidVoid/smudge/commit/725dd54e1e54cb28791929e5bfc10ada635ea339))
- *(widgets)* Add a docking layout model - ([01d015e](https://github.com/QaidVoid/smudge/commit/01d015e8c59d948785fb2468a79fddf47c70d18a))
- *(widgets)* Reorderable keyed lists by drag and by Alt+arrow - ([306ba6c](https://github.com/QaidVoid/smudge/commit/306ba6c9f0345374dc95db8acd483c5ccf68b910))
- *(widgets)* Add a horizontal scrollbar - ([676b564](https://github.com/QaidVoid/smudge/commit/676b56427a500353e119d89ea74970faafdb855c))
- [**breaking**] Mark a field invalid and tell a screen reader why - ([4b38583](https://github.com/QaidVoid/smudge/commit/4b38583cb5b1fc2df9000d46e6df6ad661b0ce0d))
- Reveal the focus and auto-scroll a drag on both axes - ([c1a962d](https://github.com/QaidVoid/smudge/commit/c1a962d32484f130ce102a3a531a3782209e1f08))
- Scroll sideways with Shift and pass on what a view cannot use - ([8ef1e05](https://github.com/QaidVoid/smudge/commit/8ef1e05733d0de91f5193dc37c5ce99172505e4d))

### 🐛 Bug Fixes

- *(a11y)* Send a node again when its description or states change - ([e2b881c](https://github.com/QaidVoid/smudge/commit/e2b881c133d67dd1893261446981349abb0cc54e))
- *(core)* Treat an empty accessible description as none - ([a952485](https://github.com/QaidVoid/smudge/commit/a952485d6776090d5dafdb988a365f7c09870ff7))
- *(core)* Keep layout scales and damage bounds consistent - ([a8362fd](https://github.com/QaidVoid/smudge/commit/a8362fdcfe98250ac2a20f3d2e086cf92152caec))
- *(core)* Place toast overlays above their hosts - ([980b170](https://github.com/QaidVoid/smudge/commit/980b1701e318470a89e11924908526776ad5d2b6))
- *(core)* Stop animating a widget scrolled out of sight - ([92fa45d](https://github.com/QaidVoid/smudge/commit/92fa45d1bf4aff2f40f8a4e8b4d72090e13efb4b))
- *(core)* Clear file hover on unhandled drops - ([c5cf13c](https://github.com/QaidVoid/smudge/commit/c5cf13c64bd766d500dfbf745dcdac3f27e9546d))
- *(core)* Never fire a timer past what the clock can count - ([15e60da](https://github.com/QaidVoid/smudge/commit/15e60da0867fcc821715999101d4c5b8842dfa29))
- *(cpu)* Blend fractional clip edges - ([fb15dd3](https://github.com/QaidVoid/smudge/commit/fb15dd3bb32321719ddb52dc8813bbed02806c95))
- *(facade)* Test builds without the window feature - ([6d9b840](https://github.com/QaidVoid/smudge/commit/6d9b84086a49620691472d6ff643a7019ad90b88))
- *(gpu)* [**breaking**] Report target and readback errors - ([f270bb4](https://github.com/QaidVoid/smudge/commit/f270bb432635962b127128e800d8101d7da3d93f))
- *(image)* Build without raster decoders - ([e403351](https://github.com/QaidVoid/smudge/commit/e403351c624b29523d04fa35e8e5d034b173d094))
- *(platform)* Preserve native input and clipboard state - ([3324b95](https://github.com/QaidVoid/smudge/commit/3324b9527d47b42ba04cf59dca5bf4ae3fbacd5c))
- *(platform)* Service motion and window events promptly - ([8759844](https://github.com/QaidVoid/smudge/commit/875984498dd3879c155608db9ed914f306df20e8))
- *(platform)* Track Wayland file hover during drag motion - ([a2b0fd1](https://github.com/QaidVoid/smudge/commit/a2b0fd1f98b6c96567dff2e6a68b46c8412ee574))
- *(platform)* Wake the loop for drags on the shared wayland socket - ([510b806](https://github.com/QaidVoid/smudge/commit/510b8067287d78757e4268731d65462da59a14f4))
- *(platform)* Keep wasm builds clear of proptest - ([f9f8cc1](https://github.com/QaidVoid/smudge/commit/f9f8cc1e0851766b2032e1a2d252d5ceae314d21))
- *(text)* Lay mounted text out again when the fonts change - ([274206a](https://github.com/QaidVoid/smudge/commit/274206a047247ca47b473b0738437b6b95f13815))
- *(text)* Break rich text at the same width a label breaks at - ([c6356f4](https://github.com/QaidVoid/smudge/commit/c6356f4d7453a3ad1980ac9d431f1e1b2f3b92f2))
- *(text)* Fall back per character to host fonts - ([e1b3f12](https://github.com/QaidVoid/smudge/commit/e1b3f127c17608a232f9f7875a6eedc9ce9676a7))
- *(text)* Keep a label on one line at its own width - ([18185cc](https://github.com/QaidVoid/smudge/commit/18185cc65c6399ac94619a95856d5a00b6f97098))
- *(text)* Place a resized field's caret in the same frame - ([c438e18](https://github.com/QaidVoid/smudge/commit/c438e18187508fb7b9df3520f7083aa7179b6246))
- *(text)* Keep a padded text input's line inside its padding - ([c2f8ed8](https://github.com/QaidVoid/smudge/commit/c2f8ed877a7452f3e8742d0463458027725d7531))
- *(web)* Handle clipboard events targeted at the page body - ([aa067ab](https://github.com/QaidVoid/smudge/commit/aa067ab92ad69ded9bf7782cce9c06eb67a4b3e4))
- *(widgets)* Keep a tall row put when its top is at the view's top - ([c3402a8](https://github.com/QaidVoid/smudge/commit/c3402a82900b88606281815777937300c9994e17))
- *(widgets)* Keep messages visible in aligned fields - ([96cde5d](https://github.com/QaidVoid/smudge/commit/96cde5d770311759095c4639ae3d9c451ce4c591))
- *(widgets)* Pad table cell content off the cell edges - ([5f3c6b7](https://github.com/QaidVoid/smudge/commit/5f3c6b76874a43c4c847de2ad0690122a84f8dcd))

### 📚 Documentation

- *(files)* Show a picker on a worker thread - ([af43925](https://github.com/QaidVoid/smudge/commit/af43925aa3775c17cffeac5a323c53cf10260184))
- *(image)* Add an illustrated image gallery example - ([b19b053](https://github.com/QaidVoid/smudge/commit/b19b053a3b8f0d1cbb818cde8a29c5647151bb4b))
- *(image)* Explain loading and displaying images - ([fa3ae33](https://github.com/QaidVoid/smudge/commit/fa3ae3357ae2abb13b943df35b6ed8506e44b216))
- *(input)* Keys in and around overlays - ([dbefd07](https://github.com/QaidVoid/smudge/commit/dbefd07c872ff2ad735ef858a15969206726e521))
- *(layout)* Explain and snapshot right-to-left forms - ([ec81cf6](https://github.com/QaidVoid/smudge/commit/ec81cf6ff07ba089a4d872ae0e1404d98c7761bf))
- *(layout)* Show typed and opaque view helpers - ([0b482de](https://github.com/QaidVoid/smudge/commit/0b482de0be142eba79a00f793c833c4afef89ace))
- *(signals)* Group form signals in a state struct - ([f66298a](https://github.com/QaidVoid/smudge/commit/f66298a348e4296f46b3c52f26cc69cc9740e046))
- *(smudge)* Document docking with an editor example - ([5d44911](https://github.com/QaidVoid/smudge/commit/5d44911316ebe22ba667c4b67f258948b18e9629))
- *(styling)* Follow the scheme with the app's own themes - ([d89cb24](https://github.com/QaidVoid/smudge/commit/d89cb24176d52557c9c45b1bf53854a92695cdc0))
- *(widgets)* Show how to jump to a keyed list's item - ([79a3776](https://github.com/QaidVoid/smudge/commit/79a37766edd874aeac224eb38e742e422e0d8881))
- Add an example of scrolling on both axes - ([20ee288](https://github.com/QaidVoid/smudge/commit/20ee2887e9f2f892d5e329ec8604f732c2630bab))
- Bring the README and the limits up to date - ([9b23f6a](https://github.com/QaidVoid/smudge/commit/9b23f6ada3507ea00628d4f9e0231d6d66beca9d))

### ⚡ Performance

- *(core)* Track damage on a retained tile grid - ([669437b](https://github.com/QaidVoid/smudge/commit/669437b90e0f7c597964dca944f31fe6778aa984))
- *(core)* Mount only the new rows when a keyed loop grows - ([dfb98ca](https://github.com/QaidVoid/smudge/commit/dfb98cabaa40d337e7780e23e6b87eb482677cdf))
- *(core)* Reuse a node's measured sizes until it changes - ([fe0e065](https://github.com/QaidVoid/smudge/commit/fe0e06552f0ebc176e14013395890b9c8ffebf77))
- *(cpu)* [**breaking**] Rasterize large repaints across cores - ([95b50f5](https://github.com/QaidVoid/smudge/commit/95b50f5e1d8746490bb00ee2c903c6d193b8103f))
- *(markdown)* Recompute only the code lines a push changes - ([47531df](https://github.com/QaidVoid/smudge/commit/47531df2db41523cdd13d66a753a2df266f4fbbf))
- *(markdown)* Lay a code block's lines out as a block - ([414f01d](https://github.com/QaidVoid/smudge/commit/414f01da9d6e34ede3a012d51e89f17301723147))
- *(markdown)* Stream a long code block line by line - ([b6c81b4](https://github.com/QaidVoid/smudge/commit/b6c81b4378dc3de657f63daeb5f497aaf2fcbba2))
- *(text)* Reuse label layout buffers across edits - ([3628cdc](https://github.com/QaidVoid/smudge/commit/3628cdc62f071704b477ddd96bcdff13d2ab6ddb))

### 🧪 Testing

- *(core)* Allow a tree node its measure cache and stall flag - ([8a528c6](https://github.com/QaidVoid/smudge/commit/8a528c6513098772927e85bb14f038d33117366a))

### ⚙️ Miscellaneous Tasks

- *(web)* Test browser rendering and enforce a Wasm size budget - ([b324cfd](https://github.com/QaidVoid/smudge/commit/b324cfd2948e0c3e7255bd31cdd1c031a2893916))

### Bench

- *(text)* Measure large editor keystrokes and undo - ([515d085](https://github.com/QaidVoid/smudge/commit/515d0851ac9a02fa3485c40b61d5bbdd7a2dfe03))

## [0.4.0](https://github.com/QaidVoid/smudge/compare/v0.3.0...v0.4.0) - 2026-11-20

### ⛰️  Features

- *(core)* Lock the pointer to a node and hand it raw motion - ([69a1692](https://github.com/QaidVoid/smudge/commit/69a169261e62b11334a54d2d3c550aac13a25999))
- *(core)* [**breaking**] Round each corner by a radius of its own - ([4093943](https://github.com/QaidVoid/smudge/commit/4093943225a2b22867ea464d5291d93c4f884794))
- *(core)* Move paint props under springs with transition - ([b9c0cf6](https://github.com/QaidVoid/smudge/commit/b9c0cf63dd70a100239c7bbb36eda467f3ccd410))
- *(core)* [**breaking**] Report headings, links and the split divider - ([27d2ee9](https://github.com/QaidVoid/smudge/commit/27d2ee9a381a0850210bf7273d8f536c44401837))
- *(core)* [**breaking**] Report list rows' places to screen readers - ([dc092da](https://github.com/QaidVoid/smudge/commit/dc092da4424ce71fbdb11c3f6a855f98e2838c0a))
- *(core)* [**breaking**] Report checkboxes, switches and progress bars - ([2931d50](https://github.com/QaidVoid/smudge/commit/2931d50d6f111f7fa407893ca0e840c274d8d248))
- *(core)* Open overlays that escape every clip - ([f47f323](https://github.com/QaidVoid/smudge/commit/f47f3236a7dba75db8b41808692dbd4f2220b5c2))
- *(core)* [**breaking**] Let every pointer button reach the app - ([6361eee](https://github.com/QaidVoid/smudge/commit/6361eee858d335b9289b72b4fa7f57eacc2c7bab))
- *(core)* [**breaking**] Report what a remount kept - ([56a72e3](https://github.com/QaidVoid/smudge/commit/56a72e328e2f0bea4c3781f1a7eaf3989e65686c))
- *(core)* Report focus, pointer and accessibility state to devtools - ([d64a870](https://github.com/QaidVoid/smudge/commit/d64a87037748dd9c5a56e53e4a770b377664d284))
- *(core)* Trace which write wakes each binding - ([caa15aa](https://github.com/QaidVoid/smudge/commit/caa15aaa0ddd62f2c560b9117028bbb69709bdd5))
- *(core)* Let devtools inspect the widget tree - ([ea19953](https://github.com/QaidVoid/smudge/commit/ea1995315ccc6b6393b003fbe9191da8dd152909))
- *(core)* Draw a border with its own width on each side - ([447fd5c](https://github.com/QaidVoid/smudge/commit/447fd5c3600fdadfe16f294807b3291f48c4008b))
- *(core)* Fade nodes in and out as they mount and leave - ([6082f0e](https://github.com/QaidVoid/smudge/commit/6082f0e1a67c44f1b5197679bcd2a4444c5a70a0))
- *(core)* [**breaking**] Draw a subtree at an opacity as one group - ([5c284d6](https://github.com/QaidVoid/smudge/commit/5c284d67bcbfdf1dd6fcf33fac1611d8941b9224))
- *(core)* Add springs that can change target mid-motion - ([6dd0c27](https://github.com/QaidVoid/smudge/commit/6dd0c27dd19d6bf466313b1c8cda2ee7374f50ea))
- *(devtools)* Show hot reload in the panel - ([52cea79](https://github.com/QaidVoid/smudge/commit/52cea79b475b06fecdc56bc439be025b04b67703))
- *(devtools)* Show the devtools panel over a running app - ([3b12380](https://github.com/QaidVoid/smudge/commit/3b12380a12d403566dff03765a35ca8df7e35659))
- *(devtools)* Add the devtools crate with a movable panel - ([26d536a](https://github.com/QaidVoid/smudge/commit/26d536aed01ef432d19a141546a3f563c88ad6d6))
- *(devtools)* Copy a node as a test - ([5e72c6b](https://github.com/QaidVoid/smudge/commit/5e72c6b0565a39caa9070e1ad02d3f4984decf68))
- *(devtools)* Redesign the panel so each tool explains itself - ([9e7acfa](https://github.com/QaidVoid/smudge/commit/9e7acfa1e8abbf72ea6d24edf3f36182b0fe7171))
- *(devtools)* Tune the theme from a file while the app runs - ([c6b7e15](https://github.com/QaidVoid/smudge/commit/c6b7e153606dc647a79d0ba7e1ce0695b36752e0))
- *(devtools)* Show focus, hit testing and accessibility - ([66cbcb1](https://github.com/QaidVoid/smudge/commit/66cbcb1f318638be76073c47907337f081ffa64a))
- *(devtools)* Show why bindings rerun - ([98c22df](https://github.com/QaidVoid/smudge/commit/98c22dffe883cd84bd01ec8b966ff14ef12ebdb8))
- *(devtools)* Add the inspector with pick mode - ([430ced7](https://github.com/QaidVoid/smudge/commit/430ced7c93ff8278c587896a623f295e16d65608))
- *(devtools)* Outline the app's layout bounds - ([e9dee02](https://github.com/QaidVoid/smudge/commit/e9dee027a841270dbee8772128a1501586226ffd))
- *(devtools)* Flash what each frame repaints - ([8a8cf11](https://github.com/QaidVoid/smudge/commit/8a8cf119b33f8b9e97b0976460c3d73a50f4dcf5))
- *(devtools)* Add damage tint and full repaint switches - ([55b0bad](https://github.com/QaidVoid/smudge/commit/55b0bad380b6f712f45bb432ac380dba924d8be5))
- *(devtools)* Show a timeline of the app's last frames - ([5de2a18](https://github.com/QaidVoid/smudge/commit/5de2a18d93b42f3d356bf4e61b42de8ed9a7a6b0))
- *(devtools)* Keep the panel inside the window - ([a192d6a](https://github.com/QaidVoid/smudge/commit/a192d6af7aed06c0b2099143638c1ff6ffe61c5b))
- *(gpu)* Let an app draw into the interface with wgpu - ([c70ccff](https://github.com/QaidVoid/smudge/commit/c70ccff121092bef86d88953ae8fe9ed30e0e6cc))
- *(markdown)* Render markdown from a source that streams in - ([a51cf29](https://github.com/QaidVoid/smudge/commit/a51cf29991f8cd7f9b16a1002bb0c60b3b96e067))
- *(platform)* [**breaking**] Set the window's title and icon while it runs - ([6ebb712](https://github.com/QaidVoid/smudge/commit/6ebb71272c39c6eda8b3a0da5181db1f28aaa2d2))
- *(platform)* Follow the system's reduced-motion setting - ([d4774e3](https://github.com/QaidVoid/smudge/commit/d4774e36af579ac8543dde02ef963ad17d90d169))
- *(platform)* Lend the window's native handles to dialogs - ([f4a5b6a](https://github.com/QaidVoid/smudge/commit/f4a5b6a64cece1aab0a8796e960ecb6406248643))
- *(platform)* Read reduced motion on Windows and macOS - ([2be2828](https://github.com/QaidVoid/smudge/commit/2be282856759949482b50f6eaf67cfa1dc8d55b4))
- *(text)* Report a scope's selection to readers block by block - ([3da670a](https://github.com/QaidVoid/smudge/commit/3da670a554b54dc11cc2ad9b7f3edc1d39267d25))
- *(widgets)* Add checkboxes, switches, sliders and number fields - ([34b0663](https://github.com/QaidVoid/smudge/commit/34b06638f71a5afd6feaf11e55aa7fd98a44549b))
- *(widgets)* Add menus, menu bars and context menus - ([3659f79](https://github.com/QaidVoid/smudge/commit/3659f792a07918313aafe888b4d06b362fd2e2f1))
- *(widgets)* Add a keyed virtual column with no list semantics - ([be579ac](https://github.com/QaidVoid/smudge/commit/be579acbf96403df53a73563f1e56ed96f49772f))
- *(widgets)* Drag the scroll thumb and page from its track - ([a24dce3](https://github.com/QaidVoid/smudge/commit/a24dce351e24721c1a85fecef5f4035bdb629ec0))
- Draw paths and add a canvas widget - ([4ce1142](https://github.com/QaidVoid/smudge/commit/4ce114278d60105ed98a2a732be49a438d073bbd))
- Add tabs - ([8f72086](https://github.com/QaidVoid/smudge/commit/8f72086b28f6af93be6180e1f9c338b5d82921c8))
- [**breaking**] Add tooltips and dropdowns - ([2f94b56](https://github.com/QaidVoid/smudge/commit/2f94b562f013edec81e1d233bab6cae272863dbd))
- [**breaking**] Let screen readers reach and press links inside text - ([a79a5fc](https://github.com/QaidVoid/smudge/commit/a79a5fc14cbe93dfe433c3c32c523050e86c41f5))
- [**breaking**] Report the caret and selection of text fields to readers - ([a75253b](https://github.com/QaidVoid/smudge/commit/a75253b26b3ad88ed138f75e9bcea5380cfdadd5))
- [**breaking**] Read labels and rich text line by line to screen readers - ([61c61a1](https://github.com/QaidVoid/smudge/commit/61c61a1a7d7350099e3e53042c85ecf7577292cb))
- [**breaking**] Speak announcements and streamed blocks to screen readers - ([f8b99af](https://github.com/QaidVoid/smudge/commit/f8b99af1b79dac3bb22117927aac067c447872dc))
- Pass call sites through widget constructors - ([681d396](https://github.com/QaidVoid/smudge/commit/681d39697c9ed644d5ba5e9551f045e62a208c5f))
- [**breaking**] Draw variable fonts at the weight the text asks for - ([cc12cee](https://github.com/QaidVoid/smudge/commit/cc12cee36973fbd7139ee38aa3ea4a8822fb8262))

### 🐛 Bug Fixes

- *(core)* Tell screen readers where a scroll moves nodes - ([b5ba1bb](https://github.com/QaidVoid/smudge/commit/b5ba1bb8def0b636c43759638ec7c8df28422b9a))
- *(core)* Keep layout rectangles finite for any length - ([c85c506](https://github.com/QaidVoid/smudge/commit/c85c506eef0eee3ecc688d5f7c5d93e76c0af4d6))
- *(core)* Keep fading nodes in their place until they go - ([0f9e51b](https://github.com/QaidVoid/smudge/commit/0f9e51b389bbbf9e0294c79f36b608619810586a))
- *(core)* Keep transitions true to colors, text and the projection - ([b1d1298](https://github.com/QaidVoid/smudge/commit/b1d12984b50fcb1ceb379f7d7866262a3cf83a65))
- *(devtools)* Reach the panel by keyboard and stop repeated work - ([e63e3b4](https://github.com/QaidVoid/smudge/commit/e63e3b4eb8b56810192fe78edc703a93c0ab1209))
- *(devtools)* Record the frames a signal write wakes - ([915eb69](https://github.com/QaidVoid/smudge/commit/915eb69a892356a2d6d5c2402981261e457f55be))
- *(text)* Keep selection scopes in step with changing text - ([56cb076](https://github.com/QaidVoid/smudge/commit/56cb0760e0109ac032896a9380370870d8115f1e))

### 📚 Documentation

- Add an editor example of menus, tabs and controls - ([00d12ab](https://github.com/QaidVoid/smudge/commit/00d12abbdf307608205d14df11bbfca4fe324b52))
- Add the devtools guide - ([bd778a8](https://github.com/QaidVoid/smudge/commit/bd778a8e20d3086826dfa2ac29468f22066f31b7))

### ⚡ Performance

- *(markdown)* Parse one long pushed block in linear time - ([1a697e3](https://github.com/QaidVoid/smudge/commit/1a697e3b92244920df7b7ac38c1e536b2b232dcc))

## [0.3.0](https://github.com/QaidVoid/smudge/compare/v0.2.0...v0.3.0) - 2026-11-18

### ⛰️  Features

- *(cargo-smudge)* Add the new and init commands - ([8bac863](https://github.com/QaidVoid/smudge/commit/8bac8637645bf9a133fed9813a138a5c6f67bb62))
- *(cargo-smudge)* Refuse patches that change the state's layout - ([37930f2](https://github.com/QaidVoid/smudge/commit/37930f2bea60557a37e77886f45b3c590f5fba25))
- *(cargo-smudge)* Share statics and guard renumbered closures - ([bb090f1](https://github.com/QaidVoid/smudge/commit/bb090f16fc532757417de5798ea0db43475e3dc2))
- *(cargo-smudge)* Patch edits to workspace library crates - ([1ca11ea](https://github.com/QaidVoid/smudge/commit/1ca11ead5bebd1e78cf9011dce05a0fa164cf817))
- *(core)* Keep the signals a build made across a hot patch - ([6e4f939](https://github.com/QaidVoid/smudge/commit/6e4f939ff34e6aba98422e463c55f4731ee32771))
- *(core)* Add divider cursors and the splitter role - ([d2d8578](https://github.com/QaidVoid/smudge/commit/d2d85784f7a0025e3e925d889ce34d03d1247cb8))
- *(core)* Let a node ask to show a rectangle of itself - ([467313f](https://github.com/QaidVoid/smudge/commit/467313f1ce628f96aaa3ac4afd9d51599503ef05))
- *(core)* Add drag-over and drag observer events - ([248971e](https://github.com/QaidVoid/smudge/commit/248971eac3bd34892eaf8a29cf5bf9e7558964bb))
- *(core)* Let a node respond to the pointer in a region - ([fe1de32](https://github.com/QaidVoid/smudge/commit/fe1de329e044a0375f81fd9ec96f92556bfc69ad))
- *(core)* Add a reactive read of the window's input focus - ([177eb4d](https://github.com/QaidVoid/smudge/commit/177eb4d2d23989169ae0af53ce58648e6a977ebb))
- *(core)* Scroll the focused node into view - ([0f8de09](https://github.com/QaidVoid/smudge/commit/0f8de09eae1390fab1675f91d5a10271bcf54062))
- *(core)* Remount the root of an app - ([817abed](https://github.com/QaidVoid/smudge/commit/817abed3c9faeb136517df72f57185a9a98e5e8a))
- *(core)* Clip widget content inside its own border - ([9422a8c](https://github.com/QaidVoid/smudge/commit/9422a8c980f469ff83536f43e016a9ba5c049b53))
- *(gpu)* Load vello pipelines from a per-user cache - ([f927b96](https://github.com/QaidVoid/smudge/commit/f927b96a86af686b8384cb314f87550c429a1acf))
- *(platform)* Add a hot view entry point with a configure step - ([d480a5f](https://github.com/QaidVoid/smudge/commit/d480a5f6f843c56164839779a40e7b0b45954abb))
- *(platform)* Add run_view and the hot reload receiver - ([04d214d](https://github.com/QaidVoid/smudge/commit/04d214d9438a3f3b401f78c122e820fba1e2cf53))
- *(platform)* [**breaking**] Start windows on the CPU renderer by default - ([cf430f1](https://github.com/QaidVoid/smudge/commit/cf430f13740a190d81b9ad09b830e705ff53e71d))
- *(smudge)* [**breaking**] Add opt-out a11y and bundled-fonts features - ([2a38617](https://github.com/QaidVoid/smudge/commit/2a386170e30f2d1828b5ed52a5d38a4f5ec1f5a0))
- *(text)* Let an app's own fonts be its only font source - ([2ae1dc3](https://github.com/QaidVoid/smudge/commit/2ae1dc3c7298dfd24c20c77412256b304cecc64e))
- *(text)* Select and copy across text blocks - ([d43848d](https://github.com/QaidVoid/smudge/commit/d43848dbc5ea83c4a89f4b922ff09ab4a1260cfd))
- *(text)* Add rich text spans - ([236fb6c](https://github.com/QaidVoid/smudge/commit/236fb6c93f0d1ca5ba545cb2fb0f9448c940adef))
- *(text)* [**breaking**] Draw missing bold and italic synthesized - ([1fa6da2](https://github.com/QaidVoid/smudge/commit/1fa6da26e973f6f236c57131314f346bfeb72acc))
- *(text)* Register an app's own fonts - ([a67815d](https://github.com/QaidVoid/smudge/commit/a67815d51ecff63268fe95610790881f8c435071))
- *(text)* Extend a selection across blocks with the keyboard - ([cfc5669](https://github.com/QaidVoid/smudge/commit/cfc5669938248be072fd61fb30fe0c9cede3a7f9))
- *(widgets)* Add resizable split panes - ([4e1d1d6](https://github.com/QaidVoid/smudge/commit/4e1d1d65fe050c6634ca5a310fee1624a5c61b8c))
- *(widgets)* Auto-scroll a scroll view while a drag is held past its edge - ([f42f9e0](https://github.com/QaidVoid/smudge/commit/f42f9e0b5570159624218cdd229ee7c1f05d1389))
- Follow the system color scheme - ([8788408](https://github.com/QaidVoid/smudge/commit/87884086989cc3b2aedda47568639e185e2f5013))
- Add cargo smudge dev hot-patch session - ([0956073](https://github.com/QaidVoid/smudge/commit/09560734ac183700e161d1db79bfac4df1cc10ae))
- Run every stored closure through a hot reload shim - ([390bf04](https://github.com/QaidVoid/smudge/commit/390bf044a55b3f2c20238e151b15d39349c29dc9))

### 🐛 Bug Fixes

- *(cargo-smudge)* Link patches with their own definitions bound - ([7703e4d](https://github.com/QaidVoid/smudge/commit/7703e4dd7be2c30a1799d20b01903a9ce3df6a38))
- *(cargo-smudge)* Follow cargo's per-unit build directory - ([fc36478](https://github.com/QaidVoid/smudge/commit/fc36478bbbc911e1a8e4e2640ffa4d97fc760ffb))
- *(cargo-smudge)* Compare the type parameters of a function too - ([ddc9f7a](https://github.com/QaidVoid/smudge/commit/ddc9f7a0f7e3cb7ddf4d509eee6c137d50dccd73))
- *(core)* Let a slot's build context reach what it mounts later - ([943fc85](https://github.com/QaidVoid/smudge/commit/943fc85fb0f2f77205649206c20071b3ea085c39))
- *(core)* Let presses pass a node that only scrolls - ([0291a2c](https://github.com/QaidVoid/smudge/commit/0291a2c6db0b82612f0504a8be9eef87a7fd87ae))
- *(core)* Use the color scheme follower's clear colors opaque - ([7cc929f](https://github.com/QaidVoid/smudge/commit/7cc929f491595750e55bfa6473b88ab0ded1184b))
- *(core)* Guard a hot closure shim by its closure type - ([d6f6a7f](https://github.com/QaidVoid/smudge/commit/d6f6a7fd299b9c833c51c82007d33cf68ac4ce5a))
- *(core)* Reveal a focus that its own handler moved - ([9d36a4e](https://github.com/QaidVoid/smudge/commit/9d36a4e776d115b7b49e7118ac792bcf56025ce6))
- *(core)* Leave the next frame's layout work after a remount - ([0204456](https://github.com/QaidVoid/smudge/commit/0204456708ebba286175a3dfcff91b4c41e292b9))
- *(cpu)* Let nothing through a clip without area - ([c58cf25](https://github.com/QaidVoid/smudge/commit/c58cf25b02c0800c4d27cf402c691df3143de838))
- *(examples)* Use the dark theme in the bench and fix two layouts - ([e9ef9af](https://github.com/QaidVoid/smudge/commit/e9ef9af424f23f2de97839e830334db4a786dee2))
- *(gpu)* Keep a bad cache file from failing the start - ([6cb3f34](https://github.com/QaidVoid/smudge/commit/6cb3f34b17f760258b947e2bc92e04f184972953))
- *(text)* Place label and paragraph text inside their padding - ([7e8964d](https://github.com/QaidVoid/smudge/commit/7e8964da568600ff4e32a768e0fa6e17d7fa1968))
- *(text)* Show a selection only in the focused field - ([ad407c8](https://github.com/QaidVoid/smudge/commit/ad407c8a8a9ae7b8347a73875f3ff18721b9f9a2))
- *(text)* Paint the background and border of text fields - ([91874d2](https://github.com/QaidVoid/smudge/commit/91874d272325d64851eb9b2d8d1e61460121b314))
- *(widgets)* End split pane content at the pane's edge - ([9836f85](https://github.com/QaidVoid/smudge/commit/9836f858806f80931eed25d9057e16c58ba1ddaf))
- *(widgets)* Stretch a list row's content to the list's width - ([07808a2](https://github.com/QaidVoid/smudge/commit/07808a25f67c51ceed335805021799a6b795d2ce))
- *(widgets)* Keep a following keyed list's end in view - ([2d4eae5](https://github.com/QaidVoid/smudge/commit/2d4eae56d3f2e473af6679cfae8c4e3701340505))

### 🚜 Refactor

- *(platform)* Drop the color scheme client's owner tracking - ([663ebd4](https://github.com/QaidVoid/smudge/commit/663ebd4a945f93a3bf820888ed3ee7cfeaa621f9))
- *(platform)* Start run_view through run_view_with - ([c637dfb](https://github.com/QaidVoid/smudge/commit/c637dfb1134484cfa16298d0668b0a092acd083c))

### 📚 Documentation

- *(core)* Say what a remount does before it returns - ([2fcaa9d](https://github.com/QaidVoid/smudge/commit/2fcaa9d3277a1f0b7c307ae8d2f82a48584ce321))
- *(smudge)* Add a tour example of panes, a log and rich text - ([aaf5318](https://github.com/QaidVoid/smudge/commit/aaf53186602c79524e4136b624bdb370fc6d6371))
- *(widgets)* Split the merged rehash doc comment - ([da04fbe](https://github.com/QaidVoid/smudge/commit/da04fbe35148cf89349c81ed1124c54483151a34))
- Add the hot reload guide - ([ff2e0be](https://github.com/QaidVoid/smudge/commit/ff2e0befaf220cf66b37c4018cc466f31cc2aa0b))

### ⚡ Performance

- *(cargo-smudge)* Allocate with mimalloc in musl builds - ([62c8f4b](https://github.com/QaidVoid/smudge/commit/62c8f4bc76fa65f1019532e87b340a3de4b39cbf))
- *(cargo-smudge)* Cut the latency of every patch - ([ee218be](https://github.com/QaidVoid/smudge/commit/ee218be206cbae0e63143601eae36c8b028906c7))
- *(cargo-smudge)* Keep the replay's incremental cache across patches - ([5529e83](https://github.com/QaidVoid/smudge/commit/5529e83774b4fbdd82fed0b1eae0673c812bd605))
- *(core)* Adopt child owners in constant time - ([0410a33](https://github.com/QaidVoid/smudge/commit/0410a335062937c287bca227811871f4c80e60fb))
- *(platform)* Draw CPU frames straight into the window buffer - ([5da8e23](https://github.com/QaidVoid/smudge/commit/5da8e23a5a6e184b199500463e9dc705580fbb66))
- *(platform)* Talk to the Wayland clipboard directly - ([dba89d5](https://github.com/QaidVoid/smudge/commit/dba89d5c62ef77a3f8fc036033747122f095338d))
- *(text)* Drop glyph names from the bundled fonts - ([730ecc4](https://github.com/QaidVoid/smudge/commit/730ecc42d39f77d14957ae1b9113ae3946d43678))

### 🧪 Testing

- *(cargo-smudge)* Await the applied patch after a broken save - ([55b0d37](https://github.com/QaidVoid/smudge/commit/55b0d3716b0aefe1777c0bc1d50fc514b19856e5))
- *(cargo-smudge)* Await a fixed lex error by what the app shows - ([faecf26](https://github.com/QaidVoid/smudge/commit/faecf26fbcd6e2dfc7dbb548af3bad8ffdd8f52c))
- *(core)* Cover inner operations under scrolls and full borders - ([7a94f07](https://github.com/QaidVoid/smudge/commit/7a94f07c3aceaf9d37610b85d927c5a12eff86e9))

### ⚙️ Miscellaneous Tasks

- Keep only the root changelog - ([5663901](https://github.com/QaidVoid/smudge/commit/5663901d66c078fa0e6c55aa15c9603f0ab99c88))
- Build on the installed stable toolchain - ([cfadc61](https://github.com/QaidVoid/smudge/commit/cfadc611a7001406f2d19671769dd2ba11c6bb47))

## [0.2.0](https://github.com/QaidVoid/smudge/compare/v0.1.0...v0.2.0) - 2026-11-13

### ⛰️  Features

- *(core)* [**breaking**] Make scroll views scroll containers in layout - ([92c6031](https://github.com/QaidVoid/smudge/commit/92c603147c2b02ed4ba417a54a39bacb5a9f2aaa))
- *(core)* Pin a flowing child in place - ([de6a6bd](https://github.com/QaidVoid/smudge/commit/de6a6bd7359cd4f283731dbcf8876067e5ee4bbc))
- *(core)* [**breaking**] Follow a scroll view to its end - ([ac09643](https://github.com/QaidVoid/smudge/commit/ac0964363145cbe70c91e89a6762c235b18de602))
- *(core)* Add root keys, autofocus and focus traps - ([6a84e85](https://github.com/QaidVoid/smudge/commit/6a84e85aabece89bfc3888127fcfc31d8692c22f))
- *(core)* Add window commands, state and cursors - ([c584c1f](https://github.com/QaidVoid/smudge/commit/c584c1f40cca783122a6dbaf72c953e82fb1795d))
- *(core)* Add channels from other threads - ([e5e15cd](https://github.com/QaidVoid/smudge/commit/e5e15cdd9f6db9901ca78ea31b38e2372be8d82a))
- *(platform)* [**breaking**] Add window options, commands and cursors - ([8be803e](https://github.com/QaidVoid/smudge/commit/8be803e9766ba90c9595a0bbaf248e9853894571))
- *(platform)* Wake the window when a message arrives - ([c3f7d91](https://github.com/QaidVoid/smudge/commit/c3f7d91fc5bdea7c07afb12e34dc4b04e2f6040a))
- *(smudge)* Export image from the prelude - ([ae45689](https://github.com/QaidVoid/smudge/commit/ae45689644e2333a7073eecab76162863da0ffd1))
- *(smudge)* Forward system-fonts and font types - ([d68a539](https://github.com/QaidVoid/smudge/commit/d68a53911784723fea6d513ad147f030d6634e8d))
- *(text)* [**breaking**] Add the multi-line text area - ([ef2416e](https://github.com/QaidVoid/smudge/commit/ef2416e57ff2691f996739c3049e16080eac772b))
- *(text)* [**breaking**] Cap label lines with an ellipsis - ([e98c012](https://github.com/QaidVoid/smudge/commit/e98c01235f6c3cb9a569755c3ea3970fe58f90c6))
- *(text)* Fall SystemUi back to the bundled sans - ([9fc52c9](https://github.com/QaidVoid/smudge/commit/9fc52c99df2e2b33170206b5341efeffb4f02525))
- *(text)* Re-export the font style types - ([9ff7aa5](https://github.com/QaidVoid/smudge/commit/9ff7aa5d4fccccaa46fc71c513aa476af85d0079))
- *(text)* Show the text cursor over a text input - ([30de236](https://github.com/QaidVoid/smudge/commit/30de236d474abb6010f718eef758e80721eae760))
- *(widgets)* Add the image widget - ([f927256](https://github.com/QaidVoid/smudge/commit/f92725662b5dacbd891a0f2f5facf432a57fe628))
- *(widgets)* Add a keyed virtual list with an anchor - ([e8d624e](https://github.com/QaidVoid/smudge/commit/e8d624ee8eca4a2826736dce858d9da87f2b7fb9))
- [**breaking**] Add premultiplied images to both renderers - ([8487574](https://github.com/QaidVoid/smudge/commit/8487574d865f84b0915f844e4eaf06339082713a))

### 🐛 Bug Fixes

- *(core)* [**breaking**] Harden focus, channels, cursors and bindings - ([5225d10](https://github.com/QaidVoid/smudge/commit/5225d10210257a22b8bd433b979942f5857fe437))
- *(core)* Let the last builder call for a property win - ([248b2c9](https://github.com/QaidVoid/smudge/commit/248b2c910fda4b695039d5e1b7df11974289cba8))
- *(examples)* Match the window theme to the dark clear color - ([e61e188](https://github.com/QaidVoid/smudge/commit/e61e188280324ba318a146cff5312959e589766d))
- *(gpu)* Keep every image drawn and retry other backends - ([72f3057](https://github.com/QaidVoid/smudge/commit/72f3057561e50ecfdacb7bc3095971dc68a0dcea))
- *(gpu)* Downscale images larger than the GPU atlas - ([05749bd](https://github.com/QaidVoid/smudge/commit/05749bdd406c9cc6c7991e3ad993477cf2a9f09f))
- *(gpu)* Request the adapter maximum storage binding limit - ([efd2ca3](https://github.com/QaidVoid/smudge/commit/efd2ca3a56a71691746f05a628b92d2ecf71f950))
- *(platform)* Pace frames where the window system does not - ([f0d327d](https://github.com/QaidVoid/smudge/commit/f0d327dd0487322e8809d628dda0820be5e0a221))
- *(platform)* End the press when the window system takes it - ([7a36fc9](https://github.com/QaidVoid/smudge/commit/7a36fc926f7fd072bf895ba7bae860473e108355))
- *(text)* [**breaking**] Correct editing edges and let the wheel pass on - ([7a34069](https://github.com/QaidVoid/smudge/commit/7a34069832dd897eb8a5356505f83529a81aa307))
- *(text)* Flatten pasted line breaks into single spaces - ([f58bff3](https://github.com/QaidVoid/smudge/commit/f58bff3c9ea83a9eef12fc8081a03b5cf1c6b01d))
- *(widgets)* [**breaking**] Correct keyed list edges and image measuring - ([2f0e017](https://github.com/QaidVoid/smudge/commit/2f0e017bd5ebf12bcc1d35156899495b85fa80f3))

### 📚 Documentation

- Correct the guide for 0.2 and replay the recorded seeds - ([327c7bc](https://github.com/QaidVoid/smudge/commit/327c7bc375a11e259ae072d2fad99f69c66e8ead))

### ⚡ Performance

- *(gpu)* Compile area antialiasing only and skip OpenGL - ([4f141a2](https://github.com/QaidVoid/smudge/commit/4f141a22d6a7bc8c06803ae5ec50e95c7e0e0225))

## [0.1.0] - 2026-10-28

### ⛰️  Features

- *(a11y)* Project widget semantics onto AccessKit - ([88550c4](https://github.com/QaidVoid/smudge/commit/88550c45fef6ba83b06b7ab613c160052afe8c17))
- *(bench)* Add measurement scenes and a renderer choice - ([007baf6](https://github.com/QaidVoid/smudge/commit/007baf6380c8938813c3cfa07166d45f63ca9b1f))
- *(bench)* Add the scene suite and measurement reports - ([d552aac](https://github.com/QaidVoid/smudge/commit/d552aac3286a909325b3afa56229bf7dab7f60e6))
- *(bench)* Record the GPU adapter and machine load in reports - ([b74177e](https://github.com/QaidVoid/smudge/commit/b74177e68c19e293831acbead2ac3b4baac67961))
- *(core)* Paint in scroll-relative coordinates - ([6b565a4](https://github.com/QaidVoid/smudge/commit/6b565a4cc8f24e16b14487a5203c62835f3883be))
- *(core)* Add the pct length builder - ([6392806](https://github.com/QaidVoid/smudge/commit/6392806dbd7bc31006de343d11900e6a4b995db7))
- *(core)* Add a clipboard and IME preedit routing - ([76dd32d](https://github.com/QaidVoid/smudge/commit/76dd32dcb25049955674e332d35daaec78a8d9b6))
- *(core)* Add timers and pointer and IME routing - ([b7c4b17](https://github.com/QaidVoid/smudge/commit/b7c4b17196940e89a23b65352e8d12acd3109a8f))
- *(core)* Add scroll offsets and wheel routing - ([030474f](https://github.com/QaidVoid/smudge/commit/030474f47cde85f009179094cd6e1e85c65db820))
- *(core)* Add keyed dynamic children - ([150323d](https://github.com/QaidVoid/smudge/commit/150323d02de0725e55b1c8b7776515ba45eb24c4))
- *(core)* Add child styling, key activation and accent tokens - ([b903479](https://github.com/QaidVoid/smudge/commit/b90347930e5d0485a3a1da6557d2617f19ad5332))
- *(core)* Add theme tokens resolved at paint time - ([9b392ee](https://github.com/QaidVoid/smudge/commit/9b392ee6d3818ea438d2bab4670576227e0792ab))
- *(core)* Add style variants resolved in a fixed order - ([7b66625](https://github.com/QaidVoid/smudge/commit/7b66625251e486e62b401e73287818a77128c24c))
- *(core)* Add keyboard focus and key routing - ([40751b2](https://github.com/QaidVoid/smudge/commit/40751b269f920fa223a5b80227f59ed896f503f3))
- *(core)* Add hit testing, hover and press routing - ([d6d934b](https://github.com/QaidVoid/smudge/commit/d6d934b36aa132c5c00a367877256f2f0408489d))
- *(core)* Add the app and the frame loop - ([e43b2c4](https://github.com/QaidVoid/smudge/commit/e43b2c454bf925a743f081b9b99209a65855b87b))
- *(core)* Add the paint pass - ([29d0647](https://github.com/QaidVoid/smudge/commit/29d0647b0c160689dd4f53809d3ac8214b3d515e))
- *(core)* Add damage accumulation and merging - ([68c799d](https://github.com/QaidVoid/smudge/commit/68c799da5e3873c1526e3fef308c18edd1cb44e3))
- *(core)* Add the layout pass - ([990f85c](https://github.com/QaidVoid/smudge/commit/990f85c63180f7b83d1b195f738e3c32ca707645))
- *(core)* Add elements, builders and reactive bindings - ([63e1dc9](https://github.com/QaidVoid/smudge/commit/63e1dc9189212501948de7bbad0ab702c47ea11a))
- *(core)* Add the widget tree arena - ([83017d4](https://github.com/QaidVoid/smudge/commit/83017d460515e7f510f869c354139e7a731bfb69))
- *(core)* Add style types and layout engine conversion - ([4505aa0](https://github.com/QaidVoid/smudge/commit/4505aa064a21daa51a56d5fc44106fb98d51d956))
- *(core)* Add the reactive API and the wake callback - ([813685f](https://github.com/QaidVoid/smudge/commit/813685f19c4298f35243c9389758901546080d77))
- *(core)* Run reactive effects on a frame-driven executor - ([1393512](https://github.com/QaidVoid/smudge/commit/1393512f1cc6a0abd709cac4f3e579edaeb24b4c))
- *(core)* Add paint operations and display list - ([2248828](https://github.com/QaidVoid/smudge/commit/2248828c236805674745ec139198e8b6ed4a08e6))
- *(core)* Add geometry and color types - ([a09fd8e](https://github.com/QaidVoid/smudge/commit/a09fd8eaa2fba7532df49bb31146118466d33c74))
- *(cpu)* Draw glyph runs from a bounded mask cache - ([c3cad5e](https://github.com/QaidVoid/smudge/commit/c3cad5ebb4af3fa474851324d9198f51a5b8c683))
- *(cpu)* Add the CPU renderer that repaints damage - ([29ea377](https://github.com/QaidVoid/smudge/commit/29ea37731359a1e9e372ce794ebfdcf4b93667e6))
- *(gpu)* Add the renderer trait and a vello renderer - ([cc81c57](https://github.com/QaidVoid/smudge/commit/cc81c57a9a2ecd5ec3bfc9f23d2f1f8ba635b847))
- *(gpu)* Add a surface presenter for wgpu windows - ([5d3d744](https://github.com/QaidVoid/smudge/commit/5d3d744b52d04e23b074989fd17218a256e2a189))
- *(paint)* Add offset display items that both renderers honor - ([37c2db9](https://github.com/QaidVoid/smudge/commit/37c2db9015e03e68e24c27811991dfdbbe0c832c))
- *(platform)* Run the CPU renderer in a browser - ([65d1895](https://github.com/QaidVoid/smudge/commit/65d1895fa2fb6eb12f78a7f2d4887411fdfe8181))
- *(platform)* Choose between the CPU and GPU renderer - ([8733b9d](https://github.com/QaidVoid/smudge/commit/8733b9d0da1ccaf3f750a8152d68b0072d990dbf))
- *(platform)* Add a damage overlay for window debugging - ([14b0ed9](https://github.com/QaidVoid/smudge/commit/14b0ed9910c4257038443c893e5ceff6929c6bb8))
- *(platform)* Skip presents that change nothing - ([b6d74a7](https://github.com/QaidVoid/smudge/commit/b6d74a787b850380a97436621148a7bbbd056bd4))
- *(platform)* Present only damage when the buffer age allows - ([d8fb2b5](https://github.com/QaidVoid/smudge/commit/d8fb2b536b0105618fcf2c290f42681a922d1130))
- *(platform)* Add the window and run loop - ([a7a4597](https://github.com/QaidVoid/smudge/commit/a7a45974388bc96bf21a495c6e2a8a98459b1c09))
- *(reactive)* Run signals on the in-house runtime - ([ca36f33](https://github.com/QaidVoid/smudge/commit/ca36f33f7eeed93b52f7078373c9e49fce810d95))
- *(smudge)* Add the facade crate, examples and docs - ([6c4c936](https://github.com/QaidVoid/smudge/commit/6c4c936cf57396dee23e056bf903528406af3896))
- *(test)* Add the headless harness for frames and damage - ([9336ff3](https://github.com/QaidVoid/smudge/commit/9336ff31aaafbea8f1db99a40d8b4141376b727e))
- *(text)* Add an opt-in feature for break dictionaries - ([dc9f444](https://github.com/QaidVoid/smudge/commit/dc9f4440f67647d8da0893b9a775df3eb448fb15))
- *(text)* Add the label widget - ([1ad9a09](https://github.com/QaidVoid/smudge/commit/1ad9a092dda33fb644c631f8c650b387cc0309b7))
- *(text)* Add undo and redo to the text input - ([bfcfc60](https://github.com/QaidVoid/smudge/commit/bfcfc609aad9a01b0001706d263c171cd6e630e2))
- *(text)* Add the text input widget - ([ef3d6a1](https://github.com/QaidVoid/smudge/commit/ef3d6a1c4d541b9e88fd450b46a2b6236ac9bd94))
- *(text)* Add the text system with bundled fonts - ([18f4e3a](https://github.com/QaidVoid/smudge/commit/18f4e3a37879afa1f51564ce6db33473eefb3c6a))
- *(widgets)* Add a virtual list with fixed row height - ([b82a9e2](https://github.com/QaidVoid/smudge/commit/b82a9e25240c13d9fbaf54b1bc60aa32e6dd5dad))
- *(widgets)* Add the scroll view - ([014f3af](https://github.com/QaidVoid/smudge/commit/014f3afc73749b67257b68b95261d1408b70f389))
- *(widgets)* Add containers and button - ([38fb5c0](https://github.com/QaidVoid/smudge/commit/38fb5c0f58ab52bf9867dbcce09163594a88e3c0))
- Run due timers without drawing a frame - ([28e7bc9](https://github.com/QaidVoid/smudge/commit/28e7bc9977ff44ce9255cc43e79fd2d747e4d2f3))
- Add platform-independent input events - ([2ecb476](https://github.com/QaidVoid/smudge/commit/2ecb4764a2d65b3bce3ca66574ef3f4d88fafbb1))
- Add IME composing and clipboard keys to text inputs - ([15473b6](https://github.com/QaidVoid/smudge/commit/15473b65655f7bfe7006108c9c897d62d1878302))

### 🐛 Bug Fixes

- *(core)* End a replaced pointer capture with its release - ([7efc7f7](https://github.com/QaidVoid/smudge/commit/7efc7f7ba907631087af3bbd18f2369f844910a2))
- *(core)* Wake no frame for writes the frame applies - ([a29caf8](https://github.com/QaidVoid/smudge/commit/a29caf8dc42d8c1386efafb0abe4f224adef3036))
- *(core)* Keep layout working after removing an absolute child - ([3dfd8a4](https://github.com/QaidVoid/smudge/commit/3dfd8a41ec1b62014e119f0d2e68e011baa28ebd))
- *(core)* Damage the pixels a clip edge passes through - ([a452807](https://github.com/QaidVoid/smudge/commit/a452807c8fefa4aafb5b0004583c839f3cd7bb4a))
- *(gpu)* Draw borders as rings and add a renderer parity test - ([a2899b9](https://github.com/QaidVoid/smudge/commit/a2899b9b1d71b8aa1cf3722bd067904cee902bc9))
- *(platform)* Keep drawing until a frame limit is reached - ([0a3d0d5](https://github.com/QaidVoid/smudge/commit/0a3d0d57737eaf5087046fcbea2257c6be01a88d))
- *(platform)* Report wheel deltas positive for scrolling down - ([2310d3a](https://github.com/QaidVoid/smudge/commit/2310d3a6be543068afcbc774e1a840c02599cff2))
- *(platform)* Time the wait for a window buffer on its own - ([5446370](https://github.com/QaidVoid/smudge/commit/544637078a03f7ab20aa0684313536b4e36093f9))
- *(platform)* Copy damage repeated across frames once - ([b647c78](https://github.com/QaidVoid/smudge/commit/b647c787047760ebde6e1b486391f75f944f35be))

### 🚜 Refactor

- *(core)* Define measure input types in smudge-core - ([6396d87](https://github.com/QaidVoid/smudge/commit/6396d8735c3584dbbb9af20b1f0794cfb44fcd19))
- *(core)* Hide the damage module and drop unused helpers - ([f956725](https://github.com/QaidVoid/smudge/commit/f9567259ff2b3d1e640854ab3739b8c9e1247d1f))

### 📚 Documentation

- Align paint coordinate docs with scroll-relative painting - ([6573737](https://github.com/QaidVoid/smudge/commit/657373784a4d52abbc13871219d644b4c82b7a5c))

### ⚡ Performance

- *(core)* Collapse scattered damage past 64 rects to the surface - ([fabb7cd](https://github.com/QaidVoid/smudge/commit/fabb7cd4116936d9f183e1c6abf933f57b98fbc0))
- *(core)* Add unchanged painted bounds to the damage once - ([e231e07](https://github.com/QaidVoid/smudge/commit/e231e07c4520668baac29585b1a7ce9d81b3fe60))
- *(cpu)* Skip offset translation when the offset is zero - ([6328653](https://github.com/QaidVoid/smudge/commit/6328653fe04344217a1299ca7bced968fdeb1311))
- *(cpu)* Cull the raster across damage rects - ([3358f00](https://github.com/QaidVoid/smudge/commit/3358f004b7a8d15ea0544a191d4239ee21d7c1d9))
- *(text)* Shape a label once and re-break it per width - ([f5b1a17](https://github.com/QaidVoid/smudge/commit/f5b1a174da42bb83c44ff35c5c26bc67d8e823e9))

### ⚙️ Miscellaneous Tasks

- Set up cargo workspace and crate skeletons - ([e0ead88](https://github.com/QaidVoid/smudge/commit/e0ead88292cadc8dd6bb09548ba3405eb01784a0))

### Build

- *(core)* Drop reactive_graph and the futures stack - ([93271ee](https://github.com/QaidVoid/smudge/commit/93271eece36c04f24b3bf58317ab94cfcb82d4f2))
