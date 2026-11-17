# Calculation Solver Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mathcad-style solve blocks (`Given` … `Find`/`Minerr`), `root(f(x), x)`, `[a; b] := …`,
and solve blocks used as functions, in WordCraft calculations.

**Architecture:**
- A pure numerical core in a new `crates/calc/src/solve.rs` works on plain `f64` vectors, with no
  units.
- The parser gains new statement and expression forms.
- Recalculation finds each block in document order and rewrites its closing statement's
  `Find(…)`/`Minerr(…)` call into an `Expr::Solve` that carries the block's equations.
- The evaluator evaluates `Expr::Solve` (and `root`) by calling the core, with units handled at
  that boundary.

**Tech Stack:** Rust 2024 workspace, crate `wordcraft-calc` (`crates/calc`).

**Spec:** `docs/superpowers/specs/2026-11-17-calculation-solver-design.md`

## Global Constraints

- **Environment.**
  - `export PATH="$HOME/.cargo/bin:$PATH"` before cargo.
  - Branch `feature/calc-solver` in `/home/alan/arath/storytold/wordcraft`.
- **Commits.** No `Co-Authored-By` or other agent attribution lines. Push nothing.
- **Language.** US spelling in prose and messages.
- **Verification standard.** A test against a Mathcad saved result passes when the two agree to
  three significant figures: `|a − b| ≤ 0.5·10^(floor(log10|b|) − 2)`. Use one shared test helper,
  `sig3(a, b)`. Every solver test also checks that its equations hold at the answer.
- **The block.**
  - A region whose whole source is `Given` opens a block.
  - The block's equations are `lhs == rhs` regions, in document order.
  - It closes at the first region whose whole right side (or whole evaluated expression) is
    `Find(…)` or `Minerr(…)`.
- **Messages (exact text).**
  - "only equations (a == b) can go between Given and Find"
  - "an equation needs a Given above it"
  - "give f a starting value" (with the unknown's name)
  - "no solution found near the guesses — the equations are still off by …; try other guesses"
  - "the solve didn't converge in N steps — try other guesses"
  - The rest follow the existing message style.
- **Reserved names.** `Given`, `Find`, `Minerr` and `root` are reserved. The existing
  reserved-name rules apply, including failing every use of a refused name.
- **Guesses.**
  - Guesses are document-wide ordinary definitions: one number, with or without a unit.
  - Inside a block's equations, an unknown's name means the unknown.
- **Results.**
  - `Find` checks that every equation holds before it returns.
  - `Minerr` minimizes `Σ (lhs − rhs)²` in SI base units.
- **Not in this round:** inequalities in a block, `Maximize`/`Minimize`, `Odesolve`,
  `root(f, x, a, b)`, vector unknowns, and `TOL`/`CTOL`.
- **Mathcad values.** Mathcad values in tests are transcribed below. Tests never read the user's
  drive.

## Review Focus

1. **A guess of zero** (`V_1 := 0 ft/sec`, a common Mathcad habit). It must solve, not divide by
   zero. Test in Task 1.
2. **A block used as a function and called over a vector where one element has no solution.**
   - Strict: the error names that element.
   - Lenient (in a case branch): only that element fails.
   - Test in Task 3.
3. **An equation whose sides don't match in dimension** (`p == z`, psi against ft). It must give
   the unit error on the closing line. Test in Task 3.
4. **A tracked-deleted `Given`.** Its equations must become "an equation needs a Given above it",
   not silently join another block. Test in Task 4.
5. **Showing a guess after the block** (`f =`). It shows the guess, 0.02, not the solution. Test
   in Task 4.

---

### Task 1: Numerical core

**Files:**
- Create: `crates/calc/src/solve.rs` (declared in `lib.rs` as `mod solve;`)
- Test: `crates/calc/src/solve/tests.rs`

**Interfaces:**
- Produces:

```rust
pub(crate) enum Mode { Find, Minerr }
pub(crate) struct Solution { pub(crate) x: Vec<f64> }
pub(crate) enum Failure {
    /// Converged, but some equation still doesn't hold (Find only): the largest |lhs − rhs| / scale.
    NoSolution { worst: f64 },
    /// Hit MAX_SOLVE_STEPS.
    NotConverged { steps: u32 },
}
/// The step limit and the "holds" tolerance; the guide states both.
pub(crate) const MAX_SOLVE_STEPS: u32 = 200;
pub(crate) const HOLDS: f64 = 1e-10;
/// `eq(x)` gives each equation's two sides, in SI, at `x` (also SI). An `Err` from `eq` stops the
/// solve and is returned as is.
pub(crate) fn solve(
    mode: Mode,
    x0: &[f64],
    eq: &mut dyn FnMut(&[f64]) -> Result<Vec<(f64, f64)>, CalcError>,
) -> Result<Result<Solution, Failure>, CalcError>;
```

- [ ] **Step 1: Write failing tests** in `solve/tests.rs`. Each asserts the answer and that every
  equation holds at it.
  - `one_unknown`: `x² == 2` from `x0 = [1]` gives `x = √2`, to relative 1e-12.
  - `zero_guess`: `x == 3` from `x0 = [0]` gives 3; `x² == 4` from `x0 = [0]` errors or gives ±2,
    and never NaN. `x == 1e-6` from `x0 = [0]` gives 1e-6.
  - `three_reservoirs`: the three equations below, in plain feet and seconds, with
    `g = 32.174048556430442`, `f = 0.03` for every pipe, `L12, L24, L23 = 800, 600, 700`,
    `d12, d23, d24 = 1, 2.1, 1.2`, `z1, z3, z4 = 838, 850, 805`, `A = π d²/4`:
    - `z1 − f·L12/d12·V12|V12|/(2g) − f·L24/d24·V24|V24|/(2g) == z4`
    - `z1 − f·L12/d12·V12|V12|/(2g) + f·L23/d23·V23|V23|/(2g) == z3`
    - `A12·V12 + A23·V23 − A24·V24 == 0`

    From `x0 = [3, 5, 5]` (V12, V23, V24), `sig3` holds for `A·V` in gal/min (× 448.83116883):
    `A12·V12 = −1589.5412631603367`, `A24·V24 = 6697.8072260949511`,
    `A23·V23 = 8287.3484892554116`. These are Mathcad's saved results in
    `Fluid Flow Analysis - 3 Reservoir Problem.xmcd`.
  - `colebrook`: `1/√f == −2·log10(e/3.7 + 2.51/(Re·√f))` with `Re = 955288.76846737019` and
    `e = 0.00022553564716200979`. From `x0 = [0.1]`, `f = 0.014988971068715593` to `sig3`, and
    also to relative 1e-12, since this one has an exact answer.
  - `find_no_solution`: `x² == −1` gives `Failure::NoSolution` with `worst > HOLDS`.
  - `minerr_closest`:
    - `x² == −1` gives `x ≈ 0`, within 1e-6.
    - The over-determined `x == 1`, `x == 3` gives `x = 2`, to 1e-12.
  - `underdetermined_nearest`: `x + y == 1` from `[0, 0]` gives `x + y = 1`, with `x ≈ y ≈ 0.5`.
  - `holds_with_zero_side`: `x − 3 == 0` from `[1]` solves. The scale comes from the guess, since
    one side is 0.
  - `step_cap`: an `eq` with no solution and a rough surface, for example `sin(1/x) == 2` from
    `[0.01]`, ends in `NoSolution` or `NotConverged`. Count the calls to `eq`: there are at most
    `(MAX_SOLVE_STEPS + 1)·(n + 1)` of them for `n` unknowns.
  - `eq_error_stops`: an `eq` that returns `Err(CalcError::TooMuchWork)` on its 3rd call makes
    `solve` return that `Err`.
- [ ] **Step 2: Run** `cargo test -p wordcraft-calc solve::` — expect a compile failure or FAIL.
- [ ] **Step 3: Implement** a Levenberg–Marquardt method with a forward-difference Jacobian.
  - **Scaling unknowns.** Scale unknown `j` by `|x0_j|`, or by 1 when that is 0.
  - **Find.** Work on residuals `(lhs − rhs)/scale_i`. `scale_i` is the largest of `|lhs|` and
    `|rhs|` at `x0` and at the current `x`, or 1 if all of those are 0. An equation holds when
    `|lhs − rhs| ≤ HOLDS · scale_i`. Find returns `Solution` only when every equation holds.
  - **Minerr.** Minimize raw `Σ(lhs − rhs)²`.
  - **Every iteration** counts toward `MAX_SOLVE_STEPS`.
- [ ] **Step 4: Run** `cargo test -p wordcraft-calc solve::` and clippy — expect PASS.
- [ ] **Step 5: Commit:** `feat(calc): numerical solver core`.

---

### Task 2: Statements, names and display

**Files:**
- Modify: `crates/calc/src/ast.rs`, `parse.rs`, `eval.rs` (`run_stmt_in`, `check_name`),
  `funcs.rs` (the reserved list) and `render.rs`
- Test: `parse/tests.rs`, `eval/tests.rs`, `render/tests.rs`

**Interfaces:**
- Produces:

```rust
// ast.rs
pub enum Stmt {
    /* existing Define, Eval */
    /// A region whose whole source is `Given`.
    Given,
    /// `lhs == rhs` alone: an equation of a solve block.
    Constraint { lhs: Expr, rhs: Expr },
    /// `[a; b; …] := body`, optionally shown.
    DefineMany { names: Vec<String>, body: Expr, show: Option<Show> },
}
pub enum SolveKind { Find, Minerr }
pub enum Expr {
    /* existing */
    /// A resolved solve block: built by recalc from `Find(…)`/`Minerr(…)`, never by the parser.
    Solve { kind: SolveKind, unknowns: Vec<String>, equations: Vec<(Expr, Expr)> },
}
/// Every name a statement defines (one for Define, several for DefineMany, none otherwise).
pub fn defined_names(s: &Stmt) -> Vec<&str>;
```

  `defined_name` stays, and returns the single name of a `Define`. `free_names` of `Expr::Solve` is
  every name its equations use, plus its unknowns. Unknowns count as uses, which ties the block to
  its guess definitions.

- [ ] **Step 1: Write failing tests.**
  - `parse_given`: `Given` parses to `Stmt::Given`, and so does ` Given `. `given` and `Given x`
    are syntax errors.
  - `parse_constraint`: `a·x == b + 1` is `Constraint { lhs, rhs }`. `a == b == c` is a syntax
    error ("an equation has one ==").
  - `parse_define_many`: `[a; b] := v` and `[a; b] := Find(x, y) =` are `DefineMany`. `[a, b] :=`,
    `[] :=` and `[a; 2] :=` are syntax errors.
  - `reserved_solver_names`: `Given := 1`, `Find := 1`, `Minerr := 1` and `root := 1` are each the
    reserved-name error.
  - `define_many_runs`: `[a; b] := [1; 2 in]` defines `a = 1` and `b = 2 in`. A 3-element right
    side gives a length error, and so does a non-vector one. Each name obeys `check_name`.
  - `unresolved_find_errors`: running `x_s := Find(x)` outside recalc errors with "Find must end a
    Given block".
  - `given_and_constraint_run_quietly`: `run_stmt_in` on `Given` or a constraint returns
    `Ok(None)` and defines nothing.
  - Render tests:
    - `Given` displays as upright text.
    - `a == b` alone displays with the bold `=` that `==` uses today.
    - `[a; b] := …` displays as a 2 × 1 column of the names.
    - The linear text round-trips through `shown_result` unchanged.

- [ ] **Step 2: Run** `cargo test -p wordcraft-calc` — expect FAIL.

- [ ] **Step 3: Implement.**
  - **`parse`.**
    - The whole trimmed source `Given` becomes `Stmt::Given`.
    - With no `:=` and no closing `=`, a root expression that is a `Compare` with exactly one `==`
      becomes `Constraint`. Every other root expression keeps today's error.
    - `define_head` accepts `[name; name; …]`.
  - **Reserved names.** Add `Given`, `Find`, `Minerr` and `root` to the reserved names that
    `check_name` refuses. Calling `Given(…)` is an error.
  - **`run_stmt_in`.**
    - `Given` and `Constraint` return `Ok(None)`.
    - `DefineMany` evaluates its body. The body must be a column vector of exactly `names.len()`
      elements, and it defines each name from its element.
    - A `Call` to `Find` or `Minerr` that reaches the evaluator gives the unresolved error.

- [ ] **Step 4: Run** `cargo test --workspace --no-fail-fast`. Only the 7 known environment
  failures may remain: hyphenation, proofing, swiss_german, review_language,
  fragmented_hidden_text, rtl_template and interface_symbols_have_glyphs. Also run clippy
  `-D warnings` and `fmt --check`.

- [ ] **Step 5: Commit:** `feat(calc): Given, equations and multi-name definitions`.

---

### Task 3: Evaluating solves, `root`, and blocks as functions

**Files:**
- Modify: `crates/calc/src/eval.rs` (`eval` for `Expr::Solve`, the `root` special form beside
  `if` in `call`, and `call_user` for per-element solving)
- Test: `crates/calc/src/eval/tests.rs`

**Interfaces:**
- Consumes: `solve::solve`, `Mode`, `Failure` and `MAX_SOLVE_STEPS` from Task 1. `Expr::Solve` and
  `SolveKind` from Task 2.
- Produces: `Expr::Solve` evaluates to one value (one unknown) or a column vector (several, in
  order).

- [ ] **Step 1: Write failing tests.** Build `Expr::Solve` with a small test helper that parses
  equation strings and unknown names.
  - `find_with_units`:
    - Guess `x := 1 in`, equation `x^2 == 2 in^2` gives `√2 in`.
    - The result's dimension is the guess's.
    - Two unknowns give a column vector, in order.
  - `missing_guess`:
    - An unknown with no definition gives "give x a starting value".
    - A vector guess or a text guess is an error.
  - `equation_unit_mismatch` (Review Focus 3): `p := 1 psi`, equation `p == 3 ft` with unknown
    `p` gives the unit-mismatch error.
  - `guess_is_untouched`: after solving, the global `x` is still the guess.
  - `root_form`:
    - `x := 1`, `root(x^2 − 2, x)` gives √2.
    - `g2(a) := root(x^2 − a, x)` with `g2(9) =` gives 3.
    - `root` with an argument count other than 2 is the arity error.
    - `root(x^2 + 1, x)` gives the no-solution message.
  - `block_as_function`:
    - `f_t := 0.1` as the guess. The block is
      `1/√f_t == −2·log(ε_r/3.7 + 2.51/(Rn·√f_t))`, built as the body of
      `f_turb(Rn, ε_r) := Find(f_t)`.
    - `f_turb(955288.76846737019, 0.00022553564716200979)` gives `0.014988971068715593` to
      `sig3`, and its equation holds.
    - These are Mathcad's saved values in `Mathcad Verification Simple Pump Model.xmcd`.
  - `block_function_over_vector` (Review Focus 2):
    - The block `x^2 == a` for `x` (guess `x := 1`) is wrapped as `s(a) := Find(x)`.
    - `s([4; 9])` gives `[2; 3]`.
    - `s([4; −1])` strict gives an error naming element 1 (counted from the index base).
    - Inside a case branch worked out per element, only that element fails (the existing lenient
      rule).
  - `solve_counts_work`: with a small `Pass` budget, a solve ends in `TooMuchWork`.
  - `no_solution_message`: the error text contains "no solution found near the guesses" and "try
    other guesses".

- [ ] **Step 2: Run** `cargo test -p wordcraft-calc` — expect FAIL.

- [ ] **Step 3: Implement.**
  - **Guesses and SI.** Guesses come from the global environment. Pass `solve` the SI values, and
    convert the answer back to the guess's dimension.
  - **Evaluating the equations.** Evaluate them in a frame that binds the unknowns to trial values,
    with the calling frame (a function's parameters) as its parent.
  - **Each equation's sides** must be single numbers of matching dimension. Otherwise give the
    usual errors.
  - **Errors from `solve`.** Map `Failure` to the Global Constraints messages. Show the "off by"
    amount as the largest relative residual.
  - **`call_user`.** When a function's body is `Expr::Solve` and an argument is a grid, solve once
    per element, broadcasting like element-wise built-ins. Keep the existing lenient behavior.
  - **Work.** Equation evaluations already charge the pass. Also charge 1 step per solver
    iteration.

- [ ] **Step 4: Run** the workspace tests, clippy and fmt, as in Task 2.

- [ ] **Step 5: Commit:** `feat(calc): evaluate solve blocks and root`.

---

### Task 4: Blocks in recalculation

**Files:**
- Modify: `crates/calc/src/recalc.rs` (`Index::build`, `evaluate`, ownership of `DefineMany`)
- Test: `crates/calc/tests/recalc.rs`

**Interfaces:**
- Consumes: Tasks 2 and 3.
- Produces: in recalculation, a block's closing statement has its `Find(…)`/`Minerr(…)` body
  replaced by `Expr::Solve`, holding the block's equations in document order.

- [ ] **Step 1: Write failing tests** (whole documents, with the existing helpers).
  - `simple_block`:
    - `["x := 1", "Given", "x^2 == 2", "x_s := Find(x) ="]` shows `1.414…`.
    - `Given` and the equation show no result.
    - The same block closed by `Find(x) =` instead shows the same value.
  - `block_errors`:
    - An unclosed `Given` errors on `Given`.
    - A stray `x_s := Find(x)` with no block errors.
    - An equation with no `Given` above it gives "an equation needs a Given above it".
    - `y := 2` between `Given` and `Find` gives "only equations (a == b) can go between Given and
      Find" on that line.
    - A second `Given` inside an open block is an error.
    - In each case, a line using the closing region's name is upstream.
  - `deleted_given` (Review Focus 4): with the `Given` tracked as deleted, its equation lines give
    the needs-a-Given error, and the `Find` line errors.
  - `guess_shows_guess` (Review Focus 5): `f =` after the block shows the guess.
  - `define_many_block`: `[a; b] := Find(x, y)` defines both. Each is usable elsewhere. A
    duplicate of `a` elsewhere is the duplicate error.
  - `edited_member`: a block equation flagged as edited in Word makes the closing region fail
    with the existing edited-upstream error.
  - `three_reservoir_document`:
    - The full block as in Task 1, with units: `ft`, `ft/sec` guesses, `g_0` for gravity.
    - `[V_12s; V_23s; V_24s] := Find(V_12, V_23, V_24)`.
    - Then `A_12·V_12s = ? gpm`, `A_24·V_24s = ? gpm` and `A_23·V_23s = ? gpm` are each within
      `sig3` of −1589.54, 6697.81 and 8287.35. Use Mathcad's full values from Task 1.
    - The guess for each `V` is the Mathcad one (3, 5, 5 ft/sec).
  - `pump_operating_point` (`Mathcad Verification Simple Pump Model.xmcd`, transcribed):
    - Inputs:
      - `ρ_w := 999.106 kg/m^3`, `μ_w := 0.00113 Pa·sec`
      - `D_1 := 7.981 in`, `D_2 := 7.981 in`, `A_1 := π·D_1^2/4`, `A_2 := π·D_2^2/4`
      - `L_1 := 100 m`, `L_2 := 200 m`, `ε := 0.00004572 m`
      - `K_1 := 2.8 + 0.5 + 0.2`, `K_2 := 2.8 + 1.0 + 2·0.2`
      - `z_1 := 10 m`, `z_2 := 30 m`, `g_c := 32.174 ft/sec^2`
      - `flowrate := [0; 1000; 2000; 3000; 3500; 4000] gpm`
      - `head := [230; 228.5; 221; 200.5; 183.5; 157] ft`
    - Functions:
      - `Head_pump(Q) := interp(cspline(flowrate, head), flowrate, head, Q)`
      - `Rn(V, D) := D·V·ρ_w/μ_w`
      - The Colebrook block as `f_turb(R, ε_r) := Find(f_t)`, with guess `f_t := 0.1`
      - `f_lam(R) := 64/R`
      - `friction(R, ε_r) := f_turb(R, ε_r) if R > 2300, f_lam(R) otherwise`
      - `h_L(Q) := friction(Rn(Q/A_2, D_2), ε/D_2)·L_2/D_2·(Q/A_2)^2/(2·g_c) + friction(Rn(Q/A_1, D_1), ε/D_1)·L_1/D_1·(Q/A_1)^2/(2·g_c)`
      - `h_1(Q) := K_1·(Q/A_1)^2/(2·g_c)`, `h_2(Q) := K_2·(Q/A_2)^2/(2·g_c)`
      - `Head_sys(Q) := z_2 − z_1 + h_L(Q) + h_1(Q) + h_2(Q)`
    - The block: guess `Q := 1000 gpm`, `Given`, `Head_pump(Q) == Head_sys(Q)`,
      `Q_op := Find(Q)`.
    - Expected, each within `sig3`:
      - `Q_op = ? gpm`: 2726.5945130250111
      - `Head_pump(Q_op) = ? ft`: 207.60972913844549
      - `friction(Rn(Q_op/A_1, D_1), ε/D_1) =`: 0.014988971068715593
      - `h_1(Q_op) = ? ft`: 16.631219949906445
  - `minerr_document`: `x := 0`, `Given`, `x == 1`, `x == 3`, `x_m := Minerr(x) =` shows 2.

- [ ] **Step 2: Run** `cargo test -p wordcraft-calc --test recalc` — expect FAIL.

- [ ] **Step 3: Implement** in `Index::build`, after parsing and before ownership is resolved.
  - **Walking the regions.** Go through the body's regions in document order, skipping
    tracked-deleted ones.
    - Open a block at `Given`.
    - Collect `Constraint`s.
    - At the first statement whose whole body or expression is a `Find`/`Minerr` call, close the
      block. Rewrite that statement into `Expr::Solve`. The call's arguments must be bare names;
      any other argument is an error.
  - **Rule errors.** Record them as early errors on the offending region.
  - **Ownership.** A `DefineMany` region owns each of its names.
  - **Graph edges.** Add an edge from each member region (`Given` and the equations) to the
    closing region. A failed or edited member then fails the closing region through the existing
    upstream rules.

- [ ] **Step 4: Run** the workspace tests, clippy and fmt, as in Task 2.

- [ ] **Step 5: Commit:** `feat(calc): solve blocks in recalculation`.

---

### Task 5: Word round trip and guide

**Files:**
- Test: `crates/calc/tests/recalc.rs`, or wherever the existing `.docx` calculation round-trip
  tests live (search for `docx::export`)
- Modify: `docs/calculations.md` (a new `## Solving` section, after "Conditions, text and sums")

- [ ] **Step 1: Write a failing round-trip test.** `block_survives_word`: a document with
  `x := 1`, `Given`, `x^2 == 2` and `x_s := Find(x) =`:
  - is exported with `docx::export` and imported with `docx::import`;
  - every region comes back with the same source, and recalc gives the same result;
  - an edit to the equation region's fingerprint flags it ⚠, and `x_s` then fails with the
    edited-upstream error.

- [ ] **Step 2: Run it.** If it already passes, keep it as a regression guard and say so.

- [ ] **Step 3: Write the guide section.**
  - **Typing a block:** `Given`, the equations with `==`, then `Find`. Include the Colebrook
    example.
  - **Guesses:** they are ordinary definitions shared across the document; the result needs a new
    name.
  - **Several unknowns:** `[a; b] :=`.
  - **`Minerr`** and **`root`**.
  - **Blocks as functions**, and calls over vectors.
  - **Accuracy:** `HOLDS = 1e-10` relative to each equation's scale, `MAX_SOLVE_STEPS = 200`, and
    the three-significant-figure check against Mathcad.
  - **Errors:** each message.
  - **What isn't supported yet:** the spec's non-goals.
  - Add `Given`, `Find`, `Minerr` and `root` to the guide's reserved-name lists.

- [ ] **Step 4: Run** `cargo test -p wordcraft-calc`. Also check `docs/calculations.md` renders:
  blank lines around lists and code blocks.

- [ ] **Step 5: Commit:** `docs(calc): solving`.
