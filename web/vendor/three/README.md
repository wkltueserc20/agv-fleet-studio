The EQ-001 viewer bundle contains Three.js r183 (npm version 0.183.2)
and its GLTFLoader addon. The upstream MIT license is included here.

The bundle entry re-exports the Three.js imports used by
`web/eq001-viewer.mjs` and `GLTFLoader` from
`three/addons/loaders/GLTFLoader.js`. It was bundled with esbuild 0.25.12
using `--bundle --format=esm --minify --legal-comments=inline`.

`animation.mjs` uses the same Three.js and esbuild versions. Its entry
exports `AnimationMixer` from `three/src/animation/AnimationMixer.js` and
`LoopOnce` from `three/src/constants.js`. EQ-003 loads it for GLB playback.
