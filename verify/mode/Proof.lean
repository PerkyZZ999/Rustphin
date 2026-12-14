-- Proof that the captured MIR of `combine_mode` meets `Spec.specs` (W-246).
--
-- The proof follows the body one MIR statement at a time (`Executes`), as in
-- Anneal's `u32_wrapping_add_expr` fixture, then shows bit by bit that the
-- returned value is the wanted mode.
module
prelude
public import Expected
import Anneal.MirWp.Execution
import Init.Data.Nat.Bitwise.Lemmas
import Init.ByCases

namespace Proof

open Trusted.MirAst Trusted.MirSemantics Anneal.MirWp

/-! ## The value -/

/-- `truncateBits .i32`, the `u32` view of a 128-bit value. -/
local notation "T" => truncateBits IntWidth.i32

theorem testBit_T (x : BitVec 128) (i : Nat) :
    (T x).toNat.testBit i = (decide (i < 32) && x.toNat.testBit i) := by
  rw [toNat_truncateBits]
  change (x.toNat % 2 ^ 32).testBit i = _
  rw [Nat.testBit_mod_two_pow]

theorem testBit_bvAnd (x y : BitVec 128) (i : Nat) :
    (bvAnd x y).toNat.testBit i = (x.toNat.testBit i && y.toNat.testBit i) := by
  unfold bvAnd
  change ((x.toNat &&& y.toNat) % 2 ^ 128).testBit i = _
  rw [Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt Nat.and_le_left x.isLt)]
  exact Nat.testBit_and x.toNat y.toNat i

theorem testBit_bvOr (x y : BitVec 128) (i : Nat) :
    (bvOr x y).toNat.testBit i = (x.toNat.testBit i || y.toNat.testBit i) := by
  unfold bvOr
  change ((x.toNat ||| y.toNat) % 2 ^ 128).testBit i = _
  rw [Nat.mod_eq_of_lt (Nat.or_lt_two_pow x.isLt y.isLt)]
  exact Nat.testBit_or x.toNat y.toNat i

/-- Bit `i` of `0o777`. -/
theorem testBit_511 (i : Nat) :
    (BitVec.ofNat 128 511).toNat.testBit i = decide (i < 9) := by
  change (511 % 2 ^ 128).testBit i = _
  match i with
  | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 => rfl
  | n + 12 =>
    have hLt : 511 % 2 ^ 128 < 2 ^ (n + 12) :=
      Nat.lt_of_lt_of_le (by decide) (Nat.pow_le_pow_right (by decide) (Nat.le_add_left 12 n))
    rw [Nat.testBit_lt_two_pow hLt]
    simp

/-- Bit `i` of `0o7000`. -/
theorem testBit_3584 (i : Nat) :
    (BitVec.ofNat 128 3584).toNat.testBit i = (decide (9 ≤ i) && decide (i < 12)) := by
  change (3584 % 2 ^ 128).testBit i = _
  match i with
  | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 => rfl
  | n + 12 =>
    have hLt : 3584 % 2 ^ 128 < 2 ^ (n + 12) :=
      Nat.lt_of_lt_of_le (by decide) (Nat.pow_le_pow_right (by decide) (Nat.le_add_left 12 n))
    rw [Nat.testBit_lt_two_pow hLt]
    simp

/-- The value the body computes, as the semantics builds it. -/
noncomputable def masked (b c : BitVec 128) : BitVec 128 := T (bvAnd (T b) (T c))

noncomputable def combined (b₁ b₂ : BitVec 128) : BitVec 128 :=
  T (bvOr (T (masked b₁ (BitVec.ofNat 128 511))) (T (masked b₂ (BitVec.ofNat 128 3584))))

theorem combined_bits (b₁ b₂ : BitVec 128) (i : Nat) :
    (combined b₁ b₂).toNat.testBit i = Spec.wantedBit b₁ b₂ i := by
  unfold combined masked Spec.wantedBit
  simp only [testBit_T, testBit_bvOr, testBit_bvAnd, testBit_511, testBit_3584]
  by_cases h9 : i < 9
  · have h32 : i < 32 := Nat.lt_trans h9 (by decide)
    have hn9 : ¬ 9 ≤ i := Nat.not_le.mpr h9
    simp [h9, h32, hn9]
  · by_cases h12 : i < 12
    · have h32 : i < 32 := Nat.lt_trans h12 (by decide)
      have h9' : 9 ≤ i := Nat.le_of_not_lt h9
      simp [h9, h12, h32, h9']
    · have h9' : ¬ i < 9 := h9
      simp [h9', h12]

/-! ## The execution -/

private theorem write_u32 (ls : List LocalSlot) (idx : LocalId) (b : BitVec 128)
    (hT : T b = b) (old : Option Val) (ls' : List LocalSlot)
    (hOld : Trusted.MirSemantics.getElem? ls idx = some (.immediate old))
    (hSet : setElem? ls idx (.immediate (some (.scalar ⟨.i32, false, b⟩))) = some ls') :
    writePlace ls entryMemory idx (.int .i32 false) (.scalar ⟨.i32, false, b⟩) =
      .ok (ls', entryMemory) := by
  have hCheck : checkVal (.scalar ⟨.i32, false, b⟩) (.int .i32 false) = true :=
    checkVal_int_iff.mpr ⟨b, rfl, hT⟩
  unfold writePlace
  rw [ite_bool_false (by rw [hCheck]; rfl), hOld, hSet]

private theorem bitAnd_u32 (b c : BitVec 128) :
    evalBinOp .bitAnd (.scalar ⟨.i32, false, b⟩) (.scalar ⟨.i32, false, c⟩) =
      .ok (.scalar ⟨.i32, false, T (bvAnd (T b) (T c))⟩) := by
  unfold evalBinOp
  dsimp only [BinOp.isShift]
  rw [IntWidth.beq_iff.mpr rfl, beq_self_eq_true false]
  rfl

private theorem bitOr_u32 (b c : BitVec 128) :
    evalBinOp .bitOr (.scalar ⟨.i32, false, b⟩) (.scalar ⟨.i32, false, c⟩) =
      .ok (.scalar ⟨.i32, false, T (bvOr (T b) (T c))⟩) := by
  unfold evalBinOp
  dsimp only [BinOp.isShift]
  rw [IntWidth.beq_iff.mpr rfl, beq_self_eq_true false]
  rfl

/-- Every step of the body, for `u32` arguments `b₁` (edited) and `b₂`
(original). -/
private theorem executes_combine (b₁ b₂ : BitVec 128)
    (hT₁ : T b₁ = b₁) (hT₂ : T b₂ = b₂) :
    Executes Captured.body_0
      (mkState 0 0 (initLocalsLoop Captured.body_0
        [.scalar ⟨.i32, false, b₁⟩, .scalar ⟨.i32, false, b₂⟩] 0
        Captured.body_0.locals))
      (.scalar ⟨.i32, false, combined b₁ b₂⟩) := by
  let v₁ : Val := .scalar ⟨.i32, false, b₁⟩
  let v₂ : Val := .scalar ⟨.i32, false, b₂⟩
  let c₁ : BitVec 128 := BitVec.ofNat 128 511
  let c₂ : BitVec 128 := BitVec.ofNat 128 3584
  let r₃ : Val := .scalar ⟨.i32, false, masked b₁ c₁⟩
  let r₅ : Val := .scalar ⟨.i32, false, masked b₂ c₂⟩
  let r₀ : Val := .scalar ⟨.i32, false, combined b₁ b₂⟩
  have hInit :
      initLocalsLoop Captured.body_0 [v₁, v₂] 0 Captured.body_0.locals =
      [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.dead, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead] := rfl
  rw [hInit]
  have hStep0 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 0 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.dead, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 1 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) := rfl
  have hStep1 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 1 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 2 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead]) := rfl
  have hStep2 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 2 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 3 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.dead, LocalSlot.dead]) := by
    have hW := write_u32 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead] 4 b₁ hT₁ none [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.dead, LocalSlot.dead] rfl rfl
    change (match writePlace _ entryMemory 4 (.int .i32 false) v₁ with
      | .error k => StepResult.fault k
      | .ok (ls, m) => StepResult.step ({ frames := [{ defId := 0, blockIdx := 0, stmtIdx := 3, locals := ls }], callerMem := ⟨[]⟩, mem := m } : State)) = _
    rw [hW]; rfl
  have hRval3 :
      evalRvalue [.int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false] [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.dead, LocalSlot.dead] entryMemory (.int .i32 false)
        (.binaryOp .bitAnd (.move ⟨4, []⟩) (.constant ⟨.int .i32 false, .scalar (BitVec.ofNat 128 511)⟩)) =
      .ok (r₃, [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead], entryMemory) := by
    unfold evalRvalue
    change
      (match evalBinOp .bitAnd v₁ (.scalar ⟨.i32, false, c₁⟩) with
       | .error k => Except.error k
       | .ok res => Except.ok (res, ([LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead] : List LocalSlot), entryMemory)) = _
    rw [bitAnd_u32]; rfl
  have hStep3 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 3 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 4 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead]) := by
    have hW := write_u32 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead] 3 (masked b₁ c₁) (truncateBits_idem _ _) none [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead] rfl rfl
    unfold evalStep bodyProg evalStatement activeFrameBody attachCallers
    dsimp only [Captured.body_0, Trusted.MirSemantics.getElem?, mkState]
    rw [ite_bool_false (rfl : (!([].isEmpty)) = false)]
    rw [hRval3]
    dsimp only
    rw [hW]
  have hStep4 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 4 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 5 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) := rfl
  have hStep5 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 5 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 6 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead]) := rfl
  have hStep6 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 6 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead]) =
      .step (mkState 0 7 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none]) := rfl
  have hStep7 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 7 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none]) =
      .step (mkState 0 8 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate (some v₂)]) := by
    have hW := write_u32 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none] 6 b₂ hT₂ none [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate (some v₂)] rfl rfl
    change (match writePlace _ entryMemory 6 (.int .i32 false) v₂ with
      | .error k => StepResult.fault k
      | .ok (ls, m) => StepResult.step ({ frames := [{ defId := 0, blockIdx := 0, stmtIdx := 8, locals := ls }], callerMem := ⟨[]⟩, mem := m } : State)) = _
    rw [hW]; rfl
  have hRval8 :
      evalRvalue [.int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false] [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate (some v₂)] entryMemory (.int .i32 false)
        (.binaryOp .bitAnd (.move ⟨6, []⟩) (.constant ⟨.int .i32 false, .scalar (BitVec.ofNat 128 3584)⟩)) =
      .ok (r₅, [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none], entryMemory) := by
    unfold evalRvalue
    change
      (match evalBinOp .bitAnd v₂ (.scalar ⟨.i32, false, c₂⟩) with
       | .error k => Except.error k
       | .ok res => Except.ok (res, ([LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none] : List LocalSlot), entryMemory)) = _
    rw [bitAnd_u32]; rfl
  have hStep8 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 8 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate (some v₂)]) =
      .step (mkState 0 9 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.immediate none]) := by
    have hW := write_u32 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate none, LocalSlot.immediate none] 5 (masked b₂ c₂) (truncateBits_idem _ _) none [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.immediate none] rfl rfl
    unfold evalStep bodyProg evalStatement activeFrameBody attachCallers
    dsimp only [Captured.body_0, Trusted.MirSemantics.getElem?, mkState]
    rw [ite_bool_false (rfl : (!([].isEmpty)) = false)]
    rw [hRval8]
    dsimp only
    rw [hW]
  have hStep9 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 9 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.immediate none]) =
      .step (mkState 0 10 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.dead]) := rfl
  have hRval10 :
      evalRvalue [.int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false, .int .i32 false] [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.dead] entryMemory (.int .i32 false)
        (.binaryOp .bitOr (.move ⟨3, []⟩) (.move ⟨5, []⟩)) =
      .ok (r₀, [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead], entryMemory) := by
    unfold evalRvalue
    change
      (match evalBinOp .bitOr r₃ r₅ with
       | .error k => Except.error k
       | .ok res => Except.ok (res, ([LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead] : List LocalSlot), entryMemory)) = _
    rw [bitOr_u32]; rfl
  have hStep10 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 10 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate (some r₃), LocalSlot.dead, LocalSlot.immediate (some r₅), LocalSlot.dead]) =
      .step (mkState 0 11 [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead]) := by
    have hW := write_u32 [LocalSlot.immediate none, LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead] 0 (combined b₁ b₂) (truncateBits_idem _ _) none [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead] rfl rfl
    unfold evalStep bodyProg evalStatement activeFrameBody attachCallers
    dsimp only [Captured.body_0, Trusted.MirSemantics.getElem?, mkState]
    rw [ite_bool_false (rfl : (!([].isEmpty)) = false)]
    rw [hRval10]
    dsimp only
    rw [hW]
  have hStep11 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 11 [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.immediate none, LocalSlot.dead]) =
      .step (mkState 0 12 [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) := rfl
  have hStep12 : evalStep (bodyProg Captured.body_0) 0 (mkState 0 12 [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.immediate none, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) =
      .step (mkState 0 13 [LocalSlot.immediate (some r₀), LocalSlot.immediate (some v₁), LocalSlot.immediate (some v₂), LocalSlot.dead, LocalSlot.dead, LocalSlot.dead, LocalSlot.dead]) := rfl
  exact .next hStep0 (.next hStep1 (.next hStep2 (.next hStep3 (.next hStep4 (.next hStep5 (.next hStep6 (.next hStep7 (.next hStep8 (.next hStep9 (.next hStep10 (.next hStep11 (.next hStep12 (.ret rfl)))))))))))))

public theorem verify : Expected.claim := by
  refine ⟨rfl, rfl, rfl, rfl, rfl, rfl, ?_, ?_⟩
  · intro id body found
    cases id with
    | zero =>
      injection found with hEq
      subst hEq
      refine bodyVerified_of_safe rfl rfl (fun args valid _ => ?_)
      unfold ValidEntryArgs at valid
      change checkArgsMatch args [.int .i32 false, .int .i32 false] = true at valid
      rw [checkArgsMatch_cons_iff] at valid
      let ⟨v₁, rest₁, hCons₁, hv₁, hRest₁⟩ := valid
      rw [checkArgsMatch_cons_iff] at hRest₁
      let ⟨v₂, rest₂, hCons₂, hv₂, hNil⟩ := hRest₁
      rw [checkArgsMatch_nil_iff] at hNil
      subst hCons₁; subst hCons₂; subst hNil
      rw [checkVal_int_iff] at hv₁ hv₂
      let ⟨b₁, hEq₁, hT₁⟩ := hv₁
      let ⟨b₂, hEq₂, hT₂⟩ := hv₂
      subst hEq₁; subst hEq₂
      exact executes_safe (executes_combine b₁ b₂ hT₁ hT₂)
    | succ id => cases found
  · intro b₁ b₂ hT₁ hT₂
    refine ⟨combined b₁ b₂, ?_, combined_bits b₁ b₂⟩
    exact behavior_of_returns rfl rfl
      (by
        unfold ValidEntryArgs
        change checkArgsMatch [.scalar ⟨.i32, false, b₁⟩, .scalar ⟨.i32, false, b₂⟩]
          [.int .i32 false, .int .i32 false] = true
        rw [checkArgsMatch_cons_iff]
        refine ⟨_, _, rfl, checkVal_int_iff.mpr ⟨b₁, rfl, hT₁⟩, ?_⟩
        rw [checkArgsMatch_cons_iff]
        exact ⟨_, _, rfl, checkVal_int_iff.mpr ⟨b₂, rfl, hT₂⟩, rfl⟩)
      (executes_returns (executes_combine b₁ b₂ hT₁ hT₂))


end Proof
