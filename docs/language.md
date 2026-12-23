# Blood++ 0.1 language reference

Blood++ extends [Blood 0.0.19](https://github.com/anomalyco/blood/tree/v0.0.19). A translation unit is UTF-8 text in a `.bpp` or `.bloodpp` file. Use `.blood` for plain Blood. The underlying rules for ownership, effects, types, pattern matching, packages and visibility apply after translation. Run `blood guide language` and `blood guide ownership` for those rules.

## Value classes

```rust
@derive(Copy, Eq)
pub class Point(x: i64, y: i64 = 0) {
    pub fn sum() -> i64 => this.x + this.y
    pub mut fn shift(dx: i64) { this.x += dx }
}
```

A class generates one struct, a constructor and companion functions. Its instances have the size, layout, copy behavior and lifetime of the Blood struct. There is no implicit allocation, class hierarchy or virtual dispatch. Use Blood traits for polymorphism and composition for shared state.

The example emits the equivalent of these definitions.

```rust
@derive(Copy, Eq)
pub struct Point { x: i64, y: i64 = 0 }
pub fn Point.new(move x: i64, move y: i64 = 0) -> Point {
    Point { x: move x, y: move y }
}
pub fn Point.sum(this: Point) -> i64 { this.x + this.y }
pub fn Point.shift(mut this: Point, dx: i64) { this.x += dx }
```

### Fields and construction

- Declare fields in parentheses or at the beginning of the body. Use a comma, semicolon or newline between fields. The two field styles are mutually exclusive.
- A declaration consisting only of `class Point(x: i64, y: i64);` is sufficient for a data type. Empty bodies are valid.
- The generated `new` accepts fields in declaration order. Its parameters take ownership, defaults follow Blood's parameter rules, and its visibility matches that of the class. Pass `move name` to transfer an owned local where Blood requires it.
- `new Point(3)` and `Point.new(3)` are equivalent. Explicit type arguments go on the class in `new Cell<str>("ok")` and on the companion in `Cell.new<str>("ok")`.
- A `static fn new` replaces the generated constructor. Its signature and the fields it initializes are up to you. See [settings.bpp](../examples/settings.bpp).
- `priv` on a field uses Blood's visibility rules. It restricts construction and mutation across package boundaries. An exported constructor can still initialize private fields.

### Methods and extensions

| Declaration | First parameter in Blood | Use |
| --- | --- | --- |
| `fn read()` | `this: C` | Borrow the receiver |
| `mut fn write(v: T)` | `mut this: C` | Change the receiver |
| `move fn take()` | `move this: C` | Consume the receiver |
| `static fn create()` | None | Call through the type |

Write `pub` or `priv` before the mode. The receiver name `this` is implicit for instance methods. In a method signature or body, `Self` denotes the enclosing type including its type parameters. Use `Self.new(...)` for companion calls. A generic class's type parameters are prepended to a method's own type parameters. Use distinct names.

```rust
pub class Pair<A, B>(first: A, second: B);

extend Pair<A, B> {
    pub move fn swap() -> Pair<B, A> {
        Pair.new(move this.second, move this.first)
    }
}
```

`extend` emits companion functions only. Use an unqualified type name in the namespace where Blood allows the companions. Put visibility on methods, and declare each name once. Extensions can also target Blood structs and enums.

### Expression bodies

`fn twice(n: u64) -> u64 => n * 2` returns the expression using Blood's tail-expression rule. This form works on free functions and methods, including signatures with `needs` and `fails`. A semicolon, the end of the containing scope or a newline ends the body. Start subsequent pipeline stages with `|>` on their own lines. For other multiline expressions, surround them with parentheses or use a block.

## Pipelines

A pipeline applies stages from left to right. Each stage uses the input **exactly once**. A function stage inserts the input before its other arguments. A single standalone `_` argument can select another slot.

| Input | Generated Blood |
| --- | --- |
| `x \|> f \|> g(2)` | `g(f(x), 2)` |
| `x \|> clamp(1, _, 9)` | `clamp(1, x, 9)` |
| `x \|> consume(move _)` | `consume(move x)` |
| `x \|> fill(mut _, 3)` | `fill(mut x, 3)` |
| `text \|> .trim() \|> .len` | `((text).trim()).len()` |
| `s \|> std.num.parse_u64?` | `std.num.parse_u64(s)?` |
| `a + b \|> twice` | `twice(a + b)` |

A stage is a named function or a dot-prefixed method with optional generic arguments, argument list and trailing `?`. The placeholder must occupy an entire argument, with an optional `move` or `mut` prefix. Methods already have a receiver. Evaluation order inside a call follows the resulting Blood call, including any arguments before the placeholder.

Pipelines accept arithmetic on the left. Assignment, comparison, boolean operators, `??`, a comma and a statement boundary delimit the input. Use parentheses around a pipeline within a larger expression, especially for mixed arithmetic, ranges, match expressions, closures and type arguments. For example, write `(a |> f) + (b |> g)`. Put a pipeline in `${...}` to evaluate it inside an interpolated string.

## Statements and paths

| Form | Expansion |
| --- | --- |
| `x := expr` | `let x = expr` |
| `x++` and `x--` | `x += 1` and `x -= 1` |
| `repeat n { ... }` | `for _ in 0u64..(n) { ... }` |
| `repeat n as i { ... }` | `for i in 0u64..(n) { ... }` |
| `guard ok else { ... }` | `if !(ok) { ... }` |
| `guard let .Some(x) = v else { return }` | `let .Some(x) = v else { return }` |
| `std::sys::Stdio` | `std.sys.Stdio` |

Short bindings accept one identifier. Postfix updates are standalone statements and produce no previous value. Blood checks overflow. A repeat count has type `u64` and the upper bound is exclusive. Parenthesize a count expression containing braces. A boolean guard runs the block on failure. Use `return`, `continue`, `break` or `fail` explicitly to exit. A pattern guard follows Blood's refutable `let` rule.

## Lexical conventions

Line and doc comments retain Blood syntax. Block comments `/* ... */` can nest. The front end replaces their contents with spaces, preserving byte length and line breaks. Strings, raw strings, byte strings, characters and literal parts of interpolated strings are protected from rewrites. Delimiter nesting is limited to 160 levels. Use Blood's raw identifiers such as `r#class` to disambiguate an extension keyword.
