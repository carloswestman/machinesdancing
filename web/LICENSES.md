# Front end libraries

Generated from `package-lock.json` by `npm run licenses -- --write`; `npm run build` fails if this
file is out of date, or if a license is not one of: MIT, MIT-0, ISC, BSD-2-Clause, BSD-3-Clause, Apache-2.0, 0BSD, BlueOak-1.0.0, CC0-1.0, Unlicense.

"Shipped" means it is in the bundle in `web/dist`; "build only" runs on the build machine and is not
in the binary. Fonts: none, the page uses the system's.

`playwright-core` (Apache-2.0, build only) drives the browser for `scripts/shoot.mjs` and `spike/measure.mjs`.
It is the library only: it downloads no browser. The guest image's headless Chromium (`CHROMIUM`) is the one it drives.

| Package | Version | License | Use |
|---|---|---|---|
| @alloc/quick-lru | 5.3.0 | MIT | build only |
| @esbuild/aix-ppc64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/android-arm | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/android-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/android-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/darwin-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/darwin-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/freebsd-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/freebsd-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-arm | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-ia32 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-loong64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-mips64el | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-ppc64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-riscv64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-s390x | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/linux-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/netbsd-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/netbsd-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/openbsd-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/openbsd-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/openharmony-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/sunos-x64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/win32-arm64 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/win32-ia32 | 0.28.2 | MIT | build only, optional platform build |
| @esbuild/win32-x64 | 0.28.2 | MIT | build only, optional platform build |
| @exodus/bytes | 1.16.0 | MIT | build only |
| @jridgewell/gen-mapping | 0.3.13 | MIT | build only |
| @jridgewell/resolve-uri | 3.1.3 | MIT | build only |
| @jridgewell/sourcemap-codec | 1.6.0 | MIT | build only |
| @jridgewell/trace-mapping | 0.3.31 | MIT | build only |
| @nodelib/fs.scandir | 2.1.5 | MIT | build only |
| @nodelib/fs.stat | 2.0.5 | MIT | build only |
| @nodelib/fs.walk | 1.2.8 | MIT | build only |
| @radix-ui/number | 1.1.3 | MIT | shipped |
| @radix-ui/primitive | 1.2.0 | MIT | shipped |
| @radix-ui/react-collection | 1.2.0 | MIT | shipped |
| @radix-ui/react-compose-refs | 1.1.5 | MIT | shipped |
| @radix-ui/react-context | 1.3.0 | MIT | shipped |
| @radix-ui/react-direction | 1.2.0 | MIT | shipped |
| @radix-ui/react-id | 1.1.4 | MIT | shipped |
| @radix-ui/react-presence | 1.1.11 | MIT | shipped |
| @radix-ui/react-primitive | 2.2.0 | MIT | shipped |
| @radix-ui/react-roving-focus | 1.2.1 | MIT | shipped |
| @radix-ui/react-scroll-area | 1.4.0 | MIT | shipped |
| @radix-ui/react-slot | 1.5.0 | MIT | shipped |
| @radix-ui/react-tabs | 1.2.1 | MIT | shipped |
| @radix-ui/react-use-callback-ref | 1.1.5 | MIT | shipped |
| @radix-ui/react-use-controllable-state | 1.3.0 | MIT | shipped |
| @radix-ui/react-use-effect-event | 0.0.5 | MIT | shipped |
| @radix-ui/react-use-is-hydrated | 0.1.3 | MIT | shipped |
| @radix-ui/react-use-layout-effect | 1.1.4 | MIT | shipped |
| @reduxjs/toolkit | 2.16.0 | MIT | shipped |
| @rollup/rollup-android-arm-eabi | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-android-arm64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-android-x64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-darwin-arm64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-darwin-x64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-freebsd-arm64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-freebsd-x64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-arm-gnueabihf | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-arm-musleabihf | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-arm64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-arm64-musl | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-loong64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-loong64-musl | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-ppc64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-ppc64-musl | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-riscv64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-riscv64-musl | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-s390x-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-x64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-linux-x64-musl | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-openbsd-x64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-openharmony-arm64 | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-win32-arm64-msvc | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-win32-ia32-msvc | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-win32-x64-gnu | 4.69.0 | MIT | build only, optional platform build |
| @rollup/rollup-win32-x64-msvc | 4.69.0 | MIT | build only, optional platform build |
| @standard-schema/spec | 1.1.0 | MIT | shipped |
| @standard-schema/utils | 0.3.0 | MIT | shipped |
| @tailwindcss/typography | 0.5.20 | MIT | build only |
| @types/d3-array | 3.2.2 | MIT | shipped |
| @types/d3-color | 3.1.3 | MIT | shipped |
| @types/d3-drag | 3.0.7 | MIT | build only |
| @types/d3-ease | 3.0.2 | MIT | shipped |
| @types/d3-interpolate | 3.0.4 | MIT | shipped |
| @types/d3-path | 3.1.1 | MIT | shipped |
| @types/d3-scale | 4.0.9 | MIT | shipped |
| @types/d3-selection | 3.0.13 | MIT | build only |
| @types/d3-shape | 3.2.0 | MIT | shipped |
| @types/d3-time | 3.0.4 | MIT | shipped |
| @types/d3-timer | 3.0.2 | MIT | shipped |
| @types/d3-transition | 3.0.9 | MIT | build only |
| @types/d3-zoom | 3.0.9 | MIT | build only |
| @types/estree | 1.0.11 | MIT | build only |
| @types/jsdom | 30.0.0 | MIT | build only |
| @types/node | 26.6.11 | MIT | build only |
| @types/react | 19.3.3 | MIT | shipped |
| @types/react-dom | 19.3.0 | MIT | shipped |
| @types/tough-cookie | 4.0.5 | MIT | build only |
| @types/use-sync-external-store | 0.0.6 | MIT | shipped |
| @typescript/typescript-aix-ppc64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-darwin-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-darwin-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-freebsd-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-freebsd-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-arm | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-loong64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-mips64el | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-ppc64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-riscv64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-s390x | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-linux-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-netbsd-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-netbsd-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-openbsd-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-openbsd-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-sunos-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-win32-arm64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @typescript/typescript-win32-x64 | 7.0.2 | Apache-2.0 | build only, optional platform build |
| @xyflow/react | 13.0.3 | MIT | build only |
| @xyflow/system | 1.0.1 | MIT | build only |
| any-promise | 1.3.0 | MIT | build only |
| anymatch | 3.1.3 | ISC | build only |
| arg | 5.0.2 | MIT | build only |
| bcp-47 | 2.1.2 | MIT | build only |
| bcp-47-match | 2.0.3 | MIT | build only |
| binary-extensions | 2.3.0 | MIT | build only |
| braces | 3.0.3 | MIT | build only |
| camelcase-css | 2.0.1 | MIT | build only |
| chokidar | 3.6.0 | MIT | build only |
| classcat | 5.0.5 | MIT | build only |
| commander | 4.1.1 | MIT | build only |
| cssesc | 3.0.0 | MIT | build only |
| csstype | 3.2.4 | MIT | shipped |
| d3-array | 3.2.5 | ISC | shipped |
| d3-color | 3.1.1 | ISC | shipped |
| d3-dispatch | 3.0.2 | ISC | build only |
| d3-drag | 3.0.1 | ISC | build only |
| d3-ease | 3.0.2 | BSD-3-Clause | shipped |
| d3-format | 3.1.3 | ISC | shipped |
| d3-interpolate | 3.0.2 | ISC | shipped |
| d3-path | 3.1.1 | ISC | shipped |
| d3-scale | 4.0.3 | ISC | shipped |
| d3-selection | 3.0.1 | ISC | build only |
| d3-shape | 3.2.1 | ISC | shipped |
| d3-time | 3.1.1 | ISC | shipped |
| d3-time-format | 4.1.1 | ISC | shipped |
| d3-timer | 3.0.2 | ISC | shipped |
| d3-transition | 3.0.2 | ISC | build only |
| d3-zoom | 3.0.1 | ISC | build only |
| data-urls | 8.0.0 | MIT | build only |
| decimal.js | 10.6.0 | MIT | build only |
| decimal.js-light | 2.5.1 | MIT | shipped |
| didyoumean | 1.2.2 | Apache-2.0 | build only |
| dlv | 1.1.3 | MIT | build only |
| entities | 9.0.0 | BSD-2-Clause | build only |
| es-errors | 1.3.0 | MIT | build only |
| es-toolkit | 1.53.2 | MIT | shipped |
| esbuild | 0.28.2 | MIT | build only |
| eventemitter3 | 5.0.4 | MIT | shipped |
| fast-glob | 3.3.3 | MIT | build only |
| fastq | 1.20.3 | ISC | build only |
| fdir | 6.5.0 | MIT | build only |
| fill-range | 7.1.1 | MIT | build only |
| fsevents | 2.3.3 | MIT | build only, optional platform build |
| function-bind | 1.1.2 | MIT | build only |
| glob-parent | 5.1.2 | ISC | build only |
| glob-parent | 5.1.2 | ISC | build only |
| glob-parent | 6.0.2 | ISC | build only |
| hasown | 2.0.4 | MIT | build only |
| html-encoding-sniffer | 7.0.0 | MIT | build only |
| immer | 11.2.14 | MIT | shipped |
| internmap | 2.0.3 | ISC | shipped |
| is-alphabetical | 2.0.1 | MIT | build only |
| is-alphanumerical | 2.0.1 | MIT | build only |
| is-binary-path | 2.1.0 | MIT | build only |
| is-core-module | 2.18.0 | MIT | build only |
| is-decimal | 2.0.1 | MIT | build only |
| is-extglob | 2.1.1 | MIT | build only |
| is-glob | 4.0.3 | MIT | build only |
| is-number | 7.0.0 | MIT | build only |
| is-potential-custom-element-name | 1.0.1 | MIT | build only |
| jiti | 1.21.7 | MIT | build only |
| jsdom | 31.0.1 | MIT | build only |
| lilconfig | 3.1.5 | MIT | build only |
| lines-and-columns | 1.2.4 | MIT | build only |
| lru-cache | 11.5.4 | BlueOak-1.0.0 | build only |
| merge2 | 1.4.1 | MIT | build only |
| micromatch | 4.0.8 | MIT | build only |
| mz | 2.7.0 | MIT | build only |
| nanoid | 3.3.20 | MIT | build only |
| normalize-path | 3.0.0 | MIT | build only |
| object-assign | 4.1.1 | MIT | build only |
| object-hash | 3.0.0 | MIT | build only |
| parse5 | 8.1.1 | MIT | build only |
| parse5-parser-stream | 8.1.1 | MIT | build only |
| path-parse | 1.0.7 | MIT | build only |
| picocolors | 1.1.1 | ISC | build only |
| picomatch | 2.3.2 | MIT | build only |
| picomatch | 2.3.2 | MIT | build only |
| picomatch | 2.3.2 | MIT | build only |
| picomatch | 4.0.7 | MIT | build only |
| pirates | 4.0.7 | MIT | build only |
| playwright-core | 1.65.2 | Apache-2.0 | build only |
| postcss | 8.5.34 | MIT | build only |
| postcss-import | 15.1.0 | MIT | build only |
| postcss-js | 4.1.0 | MIT | build only |
| postcss-load-config | 6.0.1 | MIT | build only |
| postcss-nested | 6.2.0 | MIT | build only |
| postcss-selector-parser | 6.0.10 | MIT | build only |
| postcss-selector-parser | 6.1.6 | MIT | build only |
| postcss-value-parser | 4.2.0 | MIT | build only |
| punycode | 2.3.1 | MIT | build only |
| queue-microtask | 1.2.3 | MIT | build only |
| react | 19.3.1 | MIT | shipped |
| react-compiler-runtime | 1.0.0 | MIT | build only |
| react-dom | 19.3.1 | MIT | shipped |
| react-is | 19.3.1 | MIT | shipped |
| react-redux | 9.3.1 | MIT | shipped |
| read-cache | 1.0.2 | MIT | build only |
| readdirp | 3.6.0 | MIT | build only |
| recharts | 3.11.3 | MIT | shipped |
| redux | 5.0.1 | MIT | shipped |
| redux-thunk | 3.1.0 | MIT | shipped |
| reselect | 5.2.0 | MIT | shipped |
| resolve | 1.22.14 | MIT | build only |
| reusify | 1.1.0 | MIT | build only |
| rollup | 4.69.0 | MIT | build only |
| run-parallel | 1.2.0 | MIT | build only |
| saxes | 6.0.0 | ISC | build only |
| scheduler | 0.28.0 | MIT | shipped |
| source-map-js | 1.2.4 | BSD-3-Clause | build only |
| sucrase | 3.35.1 | MIT | build only |
| supports-preserve-symlinks-flag | 1.0.0 | MIT | build only |
| tailwindcss | 3.4.19 | MIT | build only |
| thenify | 3.3.1 | MIT | build only |
| thenify-all | 1.6.0 | MIT | build only |
| tiny-invariant | 1.3.3 | MIT | shipped |
| tinyglobby | 0.2.17 | MIT | build only |
| tldts | 7.6.4 | MIT | build only |
| tldts-core | 7.6.4 | MIT | build only |
| to-regex-range | 5.0.1 | MIT | build only |
| tough-cookie | 6.1.0 | BSD-3-Clause | build only |
| tr46 | 7.0.0 | MIT | build only |
| ts-interface-checker | 0.1.13 | Apache-2.0 | build only |
| typescript | 7.0.2 | Apache-2.0 | build only |
| undici | 8.14.0 | MIT | build only |
| undici-types | 8.9.0 | MIT | build only |
| use-sync-external-store | 1.7.0 | MIT | shipped |
| util-deprecate | 1.0.2 | MIT | build only |
| victory-vendor | 38.1.1 | MIT AND ISC AND BSD-3-Clause | shipped |
| vite | 7.3.8 | MIT | build only |
| w3c-xmlserializer | 6.0.0 | MIT | build only |
| webidl-conversions | 8.0.1 | BSD-2-Clause | build only |
| whatwg-mimetype | 5.0.0 | MIT | build only |
| whatwg-url | 17.3.0 | MIT | build only |
| xml-name-validator | 5.0.0 | Apache-2.0 | build only |
| xmlchars | 2.2.0 | MIT | build only |
| zustand | 5.1.0 | MIT | build only |
