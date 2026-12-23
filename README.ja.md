# Blood++

[English](README.md) · [言語仕様](docs/language.md) · [コマンド一覧](docs/cli.md) · [サンプル](examples/)

Blood++ は [Blood](https://blood-lang.org/) に値型クラス、拡張メソッド、パイプ演算子を追加した言語です。`bloodpp` は `.bpp` と `.bloodpp` を通常の Blood に変換します。型・所有権・エフェクトの検査とネイティブコードや WebAssembly の生成には公式 Blood コンパイラを使います。

## インストール

[Blood++ v0.1.0](https://github.com/nktkt/bloodpp/releases/tag/v0.1.0) から macOS ARM64、Linux x86-64、Linux ARM64 のいずれかを選びます。展開先で `./bloodpp --version` を実行してください。ほかのディレクトリでも使う場合は、実行ファイルを `PATH` の通った場所に置きます。

型検査、テスト、ビルドには、標準ライブラリを含む [Blood 0.0.19](https://github.com/anomalyco/blood/releases/tag/v0.0.19) を用意してください。macOS では Apple Silicon と Xcode Command Line Tools、Linux では対応 CPU と Clang 16 以降が必要です。[Blood の導入手順](https://github.com/anomalyco/blood/tree/v0.0.19#get-started)も参照してください。

### ソースからビルドする場合

[Rust](https://rustup.rs/) 1.89 以降をインストールし、次のコマンドを実行します。

```sh
git clone https://github.com/nktkt/bloodpp.git
cd bloodpp
cargo install --locked --path .
bloodpp doctor
bloodpp run examples/hello.bpp
```

`Hello, Blood++! 3 × 2 = 6` と表示されれば動作しています。`bloodpp` は `PATH` と `~/.blood/bin/blood` を順に探します。別の場所にある場合は `--blood /path/to/blood` または環境変数 `BLOODPP_BLOOD` を使えます。

## はじめてのプロジェクト

```sh
bloodpp new my-app
cd my-app
bloodpp check
bloodpp test
bloodpp run
bloodpp build --release -o app
./app
```

生成した `main.bpp` を次のように書き換えると、カウンターを3回進めた値を2倍にできます。

```rust
namespace my_app

@derive(Copy)
pub class Counter(value: u64 = 0) {
    pub mut fn tick() { this.value++ }
    pub fn read() -> u64 => this.value
}

priv fn twice(n: u64) -> u64 => n * 2

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    counter := new Counter()
    repeat 3 { counter.tick() }
    answer := counter.read() |> twice
    std.sys.Stdio.write_out("答えは $answer です。\n")?
}

test "初期値から1つ進める" {
    c := Counter.new(2)
    c.tick()
    assert c.read() == 3
}
```

`bloodpp emit main.bpp` で変換後の Blood を読めます。`emit` は Blood 本体をインストールしていない環境でも使えます。

## 構文の早見表

| Blood++ | 意味 |
| --- | --- |
| `class Point(x: i64, y: i64);` | フィールドと `Point.new` を生成 |
| `new Point(2, 3)` | `Point.new(2, 3)` と同じ呼び出し |
| `fn get()` / `mut fn set()` / `move fn take()` | `this` を読み取り、変更、所有権移動のいずれで受け取るかを選択 |
| `static fn new(...) -> Self` | 独自のコンストラクタを定義 |
| `extend Point { ... }` | 既存の型にメソッドを追加 |
| `n := 2u64` | `let n = 2u64` |
| `x |> f(2)` / `x |> f(2, _)` | `f(x, 2)` / `f(2, x)` |
| `repeat 5 as i { ... }` | `i` が 0 から 4 までの繰り返し |
| `guard ok else { return }` | 条件が偽のときブロックを実行 |

## サンプルの実行

リポジトリのルートで次のコマンドを実行してください。

```sh
bloodpp run examples/pipeline.bpp -- 12
bloodpp run examples/generics.bloodpp
bloodpp test examples/settings.bpp
bloodpp run examples/ledger
bloodpp test examples/ledger
```

単一ファイルを渡した場合は独立したプログラムとして扱います。複数ファイルや依存関係を含む場合は、`package.blood` または `workspace.blood` があるディレクトリを指定します。通常の `.blood` はそのまま利用できます。ビルドは一時ディレクトリで行い、エラー位置を元のファイルに対応付けます。

Blood++ は独立したプロジェクトです。v0.1 の対象は開発初期の Blood 0.0.19 です。クラスは値型で、継承や仮想関数はありません。変更後は `cargo test --locked -- --include-ignored` で実際の Blood を含むテストを実行できます。

## エディタ連携

[VS Code 拡張](editors/vscode/)では構文の色分け、補完、クラスとメソッドの一覧、構文エラーの表示が使えます。コマンドパレットの **Blood++: Show Generated Blood** で変換結果を横に表示できます。ほかの LSP 対応エディタでは `bloodpp lsp` を標準入出力で起動します。型・所有権・エフェクトの検査には `bloodpp check` を使ってください。

## ライセンス

[MIT](LICENSE) © 2026 nktkt
