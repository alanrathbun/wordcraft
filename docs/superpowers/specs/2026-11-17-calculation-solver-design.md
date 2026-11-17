# Calculation solver — design

Step 2 of the road to the Mathcad importer (units and functions, **solver**, Excel, importer,
programs, calculus, plots). The user approved the shape of the solver on 2026-11-17.

## Why

The user is moving from Mathcad and Word to WordCraft. 122 of the 1,024 Mathcad 14/15 worksheets in
their `MathCad` folder solve something:

- 210 solve blocks in 95 files: 156 `Find` and 52 `Minerr`.
  - 143 have one unknown, 61 have two or three, and a few have up to six.
  - Almost all have as many equations as unknowns. Only 2 use inequalities.
  - 22 wrap a block in a function, like the Colebrook friction factor `f_turb(Re, e) := Find(f_turb)`.
- 52 calls to `root(f(x), x)`, all starting from a guess.

Today these worksheets can't calculate in WordCraft. Some are iterated by hand instead: the user's
heat-transfer sheet guesses wall temperatures and adjusts them until two numbers agree. A solver
lets WordCraft do that iteration.

## Goals

- Mathcad's solve blocks work in WordCraft, shaped as they are in Mathcad, so a report shows the
  governing equations and an imported worksheet maps over line for line:

  ```
  f := 0.02
  Given
      1/√f == −2·log(ε/(3.7·D) + 2.51/(Re·√f))
  f_D := Find(f) = 0.0189
  ```

- `Find`, `Minerr` and `root(f(x), x)`, with units, several unknowns, and blocks used as functions.
- An answer that isn't a solution is never shown as one.

## Non-goals (this round)

- Inequality constraints (`≤`, `≥`, `<`, `>` inside a block).
- `Maximize` and `Minimize`, `Odesolve`, symbolic solving, and `polyroots`.
- `root(f(x), x, a, b)` with a search range. None of the user's worksheets use it.
- Vector or matrix unknowns. Each unknown is one value; several unknowns give a vector result.
- Honoring Mathcad's `TOL` and `CTOL`. In WordCraft these are ordinary names.

## Anti-goals

- **Reporting a non-solution as a solution.** `Find` checks that every equation holds before it
  returns.
- **A solve that freezes the document.** Every solve counts against the existing work limit.
- **Making line order matter anywhere outside a solve block.** Everywhere else, WordCraft's
  "defined once, usable anywhere" rule stays exactly as it is.
- **A silent change to old documents.** `Given`, `Find`, `Minerr` and `root` become reserved
  names. A document that defined one gets the existing reserved-name error on the definition, and
  every use of that name fails (the rule from the previous round).

## Approaches

- **A — chosen by the user. A Mathcad-style block over several lines: `Given`, the equations,
  then `Find`.**
  - The report shows each equation.
  - Imports are line for line.
  - The cost is that a block is the one place where line order matters.
- **B — rejected. A one-line `solve(equations, unknowns, guesses)` function.**
  - It keeps WordCraft free of line order.
  - Blocks with three to six equations become unreadable single lines in a report.
  - The importer would have to merge each block into one line.

## The block

- **What starts a block.** A calculation region whose whole source is `Given` starts a block.
- **Equations.** Every following region, in document order and in the same story, up to the
  closing region, is one equation of the block. An equation is two expressions joined by a single
  top-level `==`. It displays with the bold `=` that `==` already uses.
- **What closes a block.** The closing region is the first one whose statement uses `Find(…)` or
  `Minerr(…)` as its whole right-hand side or expression:
  - `name := Find(…)`
  - `name(params) := Find(…)`
  - `[a; b; …] := Find(…)`
  - `Find(…) =`
- **Regions that aren't equations.** Inside a block, any other region is an error on that region:
  "only equations (a == b) can go between Given and Find". Ordinary definitions and results
  belong outside the block.
- **Malformed blocks.**
  - A `Given` with no closing region is an error on `Given`.
  - A `Find` or `Minerr` with no open block is an error.
  - So is an equation region outside a block: "an equation needs a Given above it".
  - A `Given` that comes while a block is open (my call) leaves that block unended: the open
    block's `Given` gets the unclosed-block error, the errors of its other members are dropped,
    and a new block opens at the second `Given`. A missing `Find` then fails only its own
    `Given`, not the next block.
- **Ignored regions.** Tracked-deleted regions are ignored: they neither open, close nor join a
  block.
- **Edited in Word.** If a region in a block was edited in Word, its closing region fails the way
  a dependent region fails today.

Outside blocks, recalculation keeps evaluating in dependency order, not document order. A block is
one unit in that graph. Its closing region depends on:

- every name its equations use, other than its unknowns and its function parameters;
- the guess definitions of its unknowns.

`Given` and the equation regions show no result. They show an error only when they are malformed.

## Unknowns and guesses

- **Unknowns.** These are the names listed in `Find(…)` or `Minerr(…)`.
- **Guesses.** Each unknown needs an ordinary definition somewhere in the document: a single
  number, with or without a unit, which is its starting value.
  - A missing guess is an error on the closing region: "give f a starting value".
  - A guess that is a vector or text is an error.
- **Dimension.** The guess's dimension is the unknown's dimension. An equation whose two sides
  don't match in dimension is the usual unit error.
- **Naming the result.** The guess keeps its own name and value everywhere else in the document.
  So the result needs another name: `f_D := Find(f)`. A document that writes `x := Find(x)` gets
  the existing duplicate-definition error. The importer's renaming rule will handle Mathcad's
  habit of doing this.
- **Inside the equations,** an unknown's name means the unknown being solved for, not the guess.

## Results

- **One unknown.** `Find(x)` gives one value, in the unknown's dimension.
- **Several unknowns.** `Find(x, y, …)` gives a column vector, in the order listed. Its elements
  may have different units.
- **Defining several names at once.** `[a; b; …] := Find(x, y, …)` defines each name from the
  matching element. This is a new definition form.
  - The number of names must match the number of elements.
  - Each name obeys the ordinary naming and duplicate rules.
  - The form is not limited to `Find`. The right side may be any expression that gives a column
    vector of that length.
- **`Find` must solve.** `Find` returns only when every equation holds. A converged answer whose
  equations are still off is an error that says how far off they are: "no solution found near the
  guesses — the equations are still off by … ; try other guesses".
- **`Minerr` finds the closest fit.** It returns the point where the equations are as close to
  holding as they can be, as Mathcad's does. It is an error only if the solve can't converge or
  gives a non-finite value.
- **Dependent regions.** A failed solve makes every region that depends on its result an upstream
  error, as usual.

## `root`

- **The form.** `root(expression, x)` solves `expression = 0` for `x`, starting from `x`'s guess
  definition. It works anywhere an expression can, including inside a function body:
  `f(a) := root(g(x, a), x)`.
- **What `x` means.** Inside the expression, `x` is the unknown being solved for.
- **Errors.** `root` follows `Find`'s rules for a missing guess, dimensions, and an answer that
  isn't a root.

## Blocks as functions

- **The form.** `name(p, q) := Find(u, …)` makes the block a function. Its parameters may appear
  in the equations. Each call solves again with the arguments given.
- **Guesses.** They come from each unknown's guess definition, as for a plain block.
- **Vector arguments.** Called with a vector argument, the function solves once per element, like
  an element-wise built-in. In a case branch worked out per element, an element whose solve fails
  fails only its own result. This is the existing lenient rule.

## Accuracy

- **How exact.** WordCraft solves to nearly full double precision. Mathcad stops at its default
  tolerance of 0.001, so a WordCraft answer may differ from a Mathcad saved result in the 4th or
  5th significant digit, by being more exact.
- **The user's verification standard.** The user's procedure requires that a result can be checked
  with a handheld calculator, and that it agrees to three significant figures.
  - Tests against Mathcad's saved results therefore pass when the two values agree to three
    significant figures. That means they differ by no more than half a unit in the third
    significant figure of Mathcad's value. For example, 207.6 ft passes against 207.61 ft, and
    208.2 ft fails.
  - The importer's result check will use the same standard.
  - Each solver test also substitutes the answer back into its equations and checks that they
    hold. That is the calculator check, done in code.
- **When an equation holds.** An equation counts as holding when its two sides agree to a small
  relative tolerance, so the test works the same in psi or in Pa. The builder picks the exact
  value and states it in the guide.
- **The equation's scale (my call).** "Holds" is judged at the answer only, never at the guesses
  or a point passed through. Equation i's scale there is
  max(|lhsᵢ|, |rhsᵢ|, Σⱼ |∂(lhsᵢ − rhsᵢ)/∂xⱼ| · sizeⱼ), the Jacobian measured at the answer. An
  equation holds when |lhsᵢ − rhsᵢ| ≤ 1e-10 · scaleᵢ. This keeps `… == 0` and `root` working,
  where one side is exactly 0: the sides are judged against how much the unknowns move them.
  - sizeⱼ is the unknown's size at the answer, |xⱼ|, but at least 1e-10 of its guess (1e-10 when
    the guess is 0), so an unknown that has gone to 0 is measured against its guess.
    - The final review's ruling had sizeⱼ = |guessⱼ|. Measured against the guess's size, a huge
      guess passed non-solutions: `x^2 == −1` from 1e9 returned −0.0037, and `x == 1, x == 3`
      from 1e12 returned 2. The answer's own size, floored at 1e-10 of the guess, refuses
      those and still passes a root at 0.
  - Where the solve stopped because no move of the unknowns reduces the differences (a
    least-squares minimum, as with equations that contradict each other), only the sides' sizes
    count.
  - Sides that are exactly equal always hold, whatever the scale (so a scale of 0 never divides
    0 by 0).
  - The iteration may scale however converges best; only this check decides.
  - The no-solution message reports the worst miss against this scale: as a percentage from 0.1%
    up, else as "x.xe-n of their size".
- **Unknowns against equations (my call).** The solver handles any number of equations against
  any number of unknowns, as a least-squares problem. That covers redundant but consistent
  equations, as Mathcad's `Find` does.
  - `Find` succeeds only when every equation holds. Too few equations for a unique answer still
    returns the answer nearest the guesses, as Mathcad does.
  - Each side of an equation must be a single value; a vector side is an error.
- **What `Minerr` minimizes (my call).** The sum of the squared differences of the two sides, in
  SI base units, which is how Mathcad holds values internally. On an inconsistent or
  over-determined system, it should then land where Mathcad's does.
  - `Find`'s solve may scale things however converges best. Only the answer matters there.
- **Guesses are document-wide (my call).** Two blocks that solve for the same name share that
  name's one guess. A Mathcad sheet that re-guesses `x` before each block gets separate names from
  the importer's renaming rule. A definition inside a block stays an error.

## Work and safety

- **Counted work.** Every evaluation of the equations during a solve counts against the
  recalculation's existing work limit. A solve also has an iteration cap.
- **Hitting a limit.** A solve that hits either limit is an error on its closing region, and
  never hangs the document.
  - The step cap gives "the solve didn't converge in N steps — try other guesses", unless every
    equation already holds at the point reached. `Find` then returns that point.
  - The work limit keeps the existing messages: "too complex to calculate — …" (or "too complex"
    for nesting too deep).
- **Calls over vectors.** Per-element calls each charge their own work.

## Display and Word

- **Display.**
  - `Given` displays as upright text.
  - Equations display with the bold `=`.
  - `Find(…)` and `Minerr(…)` display like any function call.
  - `[a; b] := …` displays as a column of names.
- **Word round trip.** All of these survive a save to `.docx` and reopening, through the existing
  hidden calculation source.
  - A block region edited in Word is flagged with the existing amber ⚠.
  - Its closing region then fails, and so does everything that depends on it.

## Editor

The new names need no new symbols. `Given`, `Find`, `Minerr` and `root` are typed as words.

## Testing

- **Unit tests** for the solver, using known solutions:
  - one and several unknowns;
  - units on the unknowns;
  - `Minerr` on an over-determined system;
  - non-convergence;
  - a guess with the wrong dimension;
  - a block used as a function;
  - `root`;
  - the work limit.
- **Recalculation tests** for every block rule above: unclosed, stray `Find`, an equation outside
  a block, a definition inside a block, a nested `Given`, a tracked-deleted region, and an edit in
  Word.
- **Values from the user's worksheets.** The worksheets are not committed. They are on the
  user's drive under `/run/media/alan/Seagate Desktop Drive/Educational/MathCad/`, and the builder
  may read them to transcribe whole inputs and saved results into tests. A test never reads the
  drive itself.
  - `Mathcad Verification Simple Pump Model.xmcd`: the Colebrook friction factor as a function,
    and the pump operating point `Q_op := Find(Q)` with `Head_pump(Q_op) = 207.60972913844549 ft`,
    checked to three significant figures.
  - At least one saved block with three unknowns.
  - The builder transcribes the inputs and saved results.
- **A Word round trip** of a document with a block.

## Left to the builder

- The numerical method. A damped Newton or Levenberg–Marquardt method with a numerical Jacobian,
  on residuals and unknowns scaled to their size, is the expected kind.
- The iteration cap and the "equation holds" tolerance, stated in the guide.
- Where the solver lives (a new module in `crates/calc`) and how blocks are found during
  recalculation.
- Error wording, following the existing messages.
- The user guide section, in the style of `docs/calculations.md`.
