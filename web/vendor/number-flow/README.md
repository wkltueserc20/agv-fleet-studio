# NumberFlow (Web Component)

`number-flow.mjs`, `lite.mjs`, and `plugins.mjs` are the self-contained ES module files of `number-flow@0.5.10` (MIT License), with internal relative imports normalized for offline serving.

The Rust workbench embeds these files at build time and serves them offline under `/assets/vendor/number-flow/`, wrapped by `web/ui-motion.mjs` for smooth `<number-flow>` digit rolling on KPIs, vehicle battery, and ECS PLC numeric readouts.

Upstream: https://github.com/barvian/number-flow
