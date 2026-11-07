# Starter source provenance

This is a local, unreleased Fino example. Fino's project license remains
unselected. These notes record provenance and third-party notices without
selecting a license for Fino or this example.

The explicit preparation recipe copies these Fino-owned library inputs from
baseline commit fbaeadf648005c66524fc92de2610855b39e35b6.

- examples/report/summary.fnl
- examples/testing/test_tools.fnl
- examples/testing/summary_tests.fnl
- examples/project/src/prepare.fnl

dependencies.sha256 freezes these inputs, the complete selected Test.Builder tree
and four vendored-source notices. Preparation verifies those bytes before creating
the destination. A changed input needs an explicit reviewed manifest update.
Its filenames are relative to the supplying Fino checkout. The prepared copy
retains this manifest as provenance, with mapped destination paths in README.md.

Test.Builder comes from lua-TestMore revision
f770bd642bac24d381d648ffec330c1f9e1110e5, with its original MIT/X11 COPYRIGHT in
vendor/testmore/COPYRIGHT. The derived module removes two import-time buffering
calls. The original source, notices, documentation, manifests and reproducible
patch remain together under vendor/testmore. Its runtime module is explicitly
optional and project-owned.

The notices directory holds FENNEL-LICENSE, ARGPARSE-LICENSE, LUNAJSON-LICENSE
and TINYTOML-LICENSE for Fino's four vendored Fennel/Lua source libraries. The
embedded Lua runtime and Rust dependency licenses require a separate distribution
review. This source-tree recipe establishes local preparation and execution.
