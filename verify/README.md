# Formal proofs with Anneal

This folder holds machine-checked proofs of Rustphin functions, made with
[Anneal](https://github.com/google/anneal) (W-246). Anneal compiles a Rust
function to MIR and checks a Lean 4 proof that the MIR meets a specification.

Anneal is alpha software (0.2.0-alpha.17, Stage 0). Its trusted base has not
had an independent audit. A proof here adds confidence; it is not a security
guarantee. The tests, fuzzing and Miri stay the project's checks.

## Run the proofs

The proofs are optional and not part of `rust-tc doctor`.

```bash
cargo install --locked cargo-anneal@0.2.0-alpha.17
cargo anneal setup
rust-tc verify
```

`rust-tc verify` refuses any other version of `cargo-anneal`, because a proof
can fail or change meaning between alpha versions. To move to a new version,
change `anneal_version` in the `justfile`, run `rust-tc verify`, and repair
the proofs that fail.

Run `rust-tc verify` after a change to a file that a unit names in its
`request.json`.

## How a unit is made

Each unit is a folder with four files:

| File | Purpose |
| --- | --- |
| `lib.rs` | A crate root that includes the production module with `#[path]`. The proof is about the file that ships, not about a copy. |
| `request.json` | The compilation and the functions to verify (`scope.roots`). |
| `Spec.lean` | The specification: what the function must do. Review it as you review an API. |
| `Proof.lean` | The proof that the captured MIR meets the specification. |

`batch.json` lists the units that `rust-tc verify` runs.

Write the specification from the documentation, the tests and the callers
before you read the function body. State what the function means, not how it
computes it. Never weaken a specification to make a proof pass. A weaker
specification needs the maintainer's approval and its own commit.

The Anneal agent skills (`cargo-anneal`, `spec-authoring`, `proof-scaling`,
`boundary-audit`) explain the method. `cargo anneal skill <name>` prints each
one.

## Verified properties

| Unit | Function | Property |
| --- | --- | --- |
| `mode` | `rustphin_core::mode::combine_mode` | For every pair of `u32` modes, the function returns. Bits 0 to 8 of the result come from the edited mode, bits 9 to 11 (setuid, setgid, sticky) come from the mode on disk, and every other bit is clear. So an edit in Properties can never add or remove a special bit. |

Two wrong versions of `mode.rs` made the proof fail. The first let the edit
write the special bits. The second dropped the sticky bit
(`docs/history/validation.md`, W-246).

## Trusted assumptions

A passing receipt depends on these assumptions. Anneal lists them in each
receipt.

- Anneal compiles the function with its own pinned nightly `rustc`, at
  `-Copt-level=0`, without overflow checks and with `panic=unwind`. Rustphin
  ships a build from the stable compiler with other options. A proof says
  nothing about a miscompilation by either compiler.
  `combine_mode` uses only bitwise operations, so overflow checks do not apply
  to it.
- Anneal's MIR semantics are experimental. Nobody has proved them equivalent
  to the behaviour of `rustc`.
- The Lean kernel, Anneal's admitted foundation and the build host are
  correct. The receipt records the axioms the proof uses (`propext`,
  `Quot.sound`) and that it has no `sorry`.
- The specification says what the maintainer means. Anneal cannot check that.

## Limits

- A unit proves the selected functions only (`selected_unit`). The receipt
  reports the other functions of the module as unverified.
- Anneal reads only a crate with no dependencies. A unit can include a module
  of a Rustphin crate only when that module uses nothing outside `std` and
  `core`.
- Profile v1 accepts only scalar code. `octal_mode` and `symbolic_mode`
  build a `String` and Anneal refuses them.
- The proofs follow the MIR step by step. A change to a function's body can
  break its proof even when the behaviour stays the same. Then repair the
  proof, not the specification.

## Candidates for later proofs

Assessed for W-246, in order of value:

1. `read_bit`, `write_bit`, `execute_bit` and `with_bit` in `mode.rs`: each
   class names its own bit, and a toggle changes only that bit. Anneal
   captures all four today. `read_bit` with a class from 3 to 10 gives no bit.
   With a class of 11 or more, it gives a wrong bit in a release build and
   panics in a debug build. The callers pass only 0 to 2, so the
   specification needs the precondition `class < 3`.
2. `percent_decode` in `rustphin-platform/src/uri.rs`: it reads URIs from
   other applications. Its closure and `char::to_digit` are outside the
   current profile.
3. `natural_cmp` in `rustphin-core/src/sort.rs`: it is a total order. It needs
   Profile v2 (slices) and loop invariants, and `sort.rs` uses `rayon`.
4. `entry_path` and `link_stays_inside` in `rustphin-core/src/archive.rs`: no
   member escapes the destination folder. They use `Path`, which
   Anneal does not model.
