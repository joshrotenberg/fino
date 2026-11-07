;; Opt-in development defaults. Setup captures values; imports run in task bodies.
;; The selected config path is canonical on this project's Unix host.
(local default-root
  (assert (string.match (. arg 0) "^(.*)/[^/]+/[^/]+/[^/]+$")
          "expected the nested development config layout"))
(local default-cargo "cargo")

(fn arguments [...]
  (local n (select :# ...))
  (assert (<= n 2) "expected [CARGO] [ROOT]; ROOT requires CARGO")
  (values (if (> n 0) (select 1 ...) default-cargo)
          (if (> n 1) (select 2 ...) default-root)))

(fn check [...]
  "Check formatting then strict Clippy with defaults. Optional CARGO overrides the tool; optional ROOT requires CARGO. Return the original live workspace."
  (local (cargo root) (arguments ...))
  ((. (require :fino_dev) :run) cargo root))

(fn test [...]
  "Run offline/locked tests with defaults. Optional CARGO overrides the tool; optional ROOT requires CARGO. Return the original live workspace."
  (local (cargo root) (arguments ...))
  ((. (require :fino_dev) :run-test) cargo root))

(fn build [...]
  "Build all targets offline/locked with defaults. Optional CARGO overrides the tool; optional ROOT requires CARGO. Return the original live workspace."
  (local (cargo root) (arguments ...))
  ((. (require :fino_dev) :run-build) cargo root))

(fn verify-rust [...]
  "Verify Rust with serial check, test and build, not the full acceptance gate. Optional CARGO overrides the tool; optional ROOT requires CARGO. Return the original live workspace aggregate."
  (local (cargo root) (arguments ...))
  ((. (require :fino_dev) :run-verify-rust) cargo root))

{:version 1 :paths [".."]
 :tasks {:check {:run check :args ["[CARGO]" "[ROOT]"]
                 :description "Check formatting then Clippy; default cargo/checkout, ROOT requires CARGO."}
         :test {:run test :args ["[CARGO]" "[ROOT]"]
                :description "Run tests offline/locked; default cargo/checkout, ROOT requires CARGO."}
         :build {:run build :args ["[CARGO]" "[ROOT]"]
                 :description "Build all targets offline/locked; default cargo/checkout, ROOT requires CARGO."}
         :verify-rust {:run verify-rust :args ["[CARGO]" "[ROOT]"]
                       :description "Verify Rust: check, test, build, not the full gate; default cargo/checkout, ROOT requires CARGO."}}}
