The EQ-001 viewer bundle contains Three.js r183 (npm version 0.183.2)
and its GLTFLoader addon. The upstream MIT license is included here.

The bundle entry re-exports the Three.js imports used by
`web/eq001-viewer.mjs` and `GLTFLoader` from
`three/addons/loaders/GLTFLoader.js`. It was bundled with esbuild 0.25.12
using `--bundle --format=esm --minify --legal-comments=inline`.
