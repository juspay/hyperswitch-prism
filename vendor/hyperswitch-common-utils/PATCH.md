# Temporary Hyperswitch common_utils patch

Source: https://github.com/juspay/hyperswitch/tree/c962d8bc87c0a220e91bbeb14b687b65b3b79220/crates/common_utils

The source is unchanged. The standalone manifest upgrades quick-xml from 0.31 to
0.41 to address RUSTSEC-2026-0194 and RUSTSEC-2026-0195. Workspace metadata is
expanded and sibling crates retain their original Hyperswitch tag. Remove this
patch when the upstream dependency uses a fixed quick-xml release.
