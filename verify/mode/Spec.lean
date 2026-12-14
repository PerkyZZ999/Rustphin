-- Specification of `rustphin_core::mode::combine_mode` (W-246).
--
-- Intent, from the module and function docs, the unit test
-- `editing_keeps_special_bits_and_changes_only_the_nine` and the caller in
-- `rustphin-view/src/properties_entry.rs`: the mode written after an edit in
-- Properties takes the nine read, write and execute bits from the edit, the
-- setuid, setgid and sticky bits from the mode on disk, and nothing else.
-- So an edit can never add or remove a special bit.
module
prelude
public import Trusted.MirSemantics

@[expose] public section

namespace Spec

open Trusted.MirAst Trusted.MirSemantics

/-- A `u32` argument or result with the low 32 bits `b`. -/
def u32 (b : BitVec 128) : Val := .scalar ⟨.i32, false, b⟩

/-- Bit `i` of the mode to write, given bit `i` of the edited mode and of the
mode on disk: the nine permission bits (0 to 8) from the edit, the three
special bits (9 to 11) from the disk, and every other bit clear. -/
def wantedBit (edited original : BitVec 128) (i : Nat) : Bool :=
  if i < 9 then edited.toNat.testBit i
  else if i < 12 then original.toNat.testBit i
  else false

/-- For every pair of `u32` modes, `combine_mode` returns, and its result has
exactly the wanted bits. -/
def combinesBits (program : Program) : Prop :=
  ∀ edited original : BitVec 128,
    truncateBits .i32 edited = edited →
    truncateBits .i32 original = original →
    ∃ result : BitVec 128,
      Behavior (entryProgForBody program 0)
        { args := [u32 edited, u32 original] }
        (.returned ⟨u32 result, ⟨[]⟩⟩) ∧
      ∀ i : Nat, result.toNat.testBit i = wantedBit edited original i

def specs : Specs := ⟨fun _ _ => True, combinesBits⟩

end Spec

end
