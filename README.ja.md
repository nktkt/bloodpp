# Blood++

[English](README.md) · [言語仕様](docs/language.md) · [コマンド一覧](docs/cli.md) · [サンプル](examples/)

Blood++ は [Blood](https://blood-lang.org/) に値型クラス、拡張メソッド、パイプ演算子を追加した言語です。`bloodpp` は `.bpp` と `.bloodpp` を通常の Blood に変換します。型・所有権・エフェクトの検査とネイティブコードや WebAssembly の生成には公式 Blood コンパイラを使います。

## インストール

[Blood++ v0.2.0](https://github.com/nktkt/bloodpp/releases/tag/v0.2.0) から macOS ARM64、Linux x86-64、Linux ARM64 のいずれかを選びます。展開先で `./bloodpp --version` を実行してください。ほかのディレクトリでも使う場合は、実行ファイルを `PATH` の通った場所に置きます。

型検査、テスト、ビルド、REPL、依存関係の取得には、標準ライブラリを含む [Blood 0.0.19](https://github.com/anomalyco/blood/releases/tag/v0.0.19) を用意してください。macOS では Apple Silicon と Xcode Command Line Tools、Linux では対応 CPU と Clang 16 以降が必要です。[Blood の導入手順](https://github.com/anomalyco/blood/tree/v0.0.19#get-started)も参照してください。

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

単一ファイルを渡した場合は独立したプログラムとして扱います。複数ファイルや依存関係を含む場合は、`package.blood` または `workspace.blood` があるディレクトリを指定します。通常の `.blood` はそのまま利用できます。コンパイル時は生成ファイルを `.bloodpp/` に分け、エラー位置を元のソースに対応付けます。

Blood++ は独立したプロジェクトです。v0.2 の対象は開発初期の Blood 0.0.19 です。クラスは値型で、継承や仮想関数はありません。変更後は `cargo test --locked -- --include-ignored` で実際の Blood を含むテストを実行できます。

## v0.2 の開発ツール

### 差分コンパイル

`check`、`lint`、`test`、`build`、`run`、`watch` は変更のないファイルの変換結果を再利用します。次のコマンドを2回実行すると、2回目は `compiled=0 reused=2 written=0` と表示されます。型や関数が変わった場合は、公式 Blood が影響を受ける定義も再検査します。

```sh
bloodpp check examples/ledger --cache-stats
bloodpp check examples/ledger --cache-stats
```

キャッシュは `.bloodpp/` に保存します。既存のプロジェクトではこのディレクトリを Git の管理対象から外してください。`--cache-dir PATH` で保存先の親ディレクトリを変更でき、`--no-cache` で今回だけ一時ディレクトリを使えます。`bloodpp clean examples/ledger` はその入力に対応するキャッシュを消去します。

### 整形とファイル監視

```sh
bloodpp fmt --check examples
bloodpp fmt --stdout examples/hello.bpp
bloodpp fmt examples/ledger
bloodpp watch examples/ledger
```

`fmt` は `.bpp` と `.bloodpp` を再帰的に整形します。`--check` は未整形のファイルがあれば終了コード1を返します。`fmt -` は標準入力から読み、結果を標準出力に書きます。`watch` は初回と変更時にビルドしてテストします。型検査だけなら `--mode check`、ライブラリのテストなら `--mode test` を指定してください。エラーを直して保存すれば再実行されます。終了は Ctrl+C です。

### 対話実行

`bloodpp repl` を起動し、次の例を1行ずつ入力します。最初の式は `42`、最後の式は `44` を返します。

```text
fn twice(n: u64) -> u64 => n * 2
n := 21u64
n |> twice
n++
n |> twice
:type n
:quit
```

`:load examples/hello.bpp` でファイル内の宣言を読み込みます。`:show` で履歴を表示し、`:undo` で直前の入力を戻せます。`:cancel` は入力途中の行を破棄し、`:reset` はセッションを初期化します。各入力は公式 Blood で検査・実行します。状態を再構築するため、保持された入力は次回以降も評価されます。標準入出力やファイル操作などのサービスを必要とする処理は一度だけ実行し、その入力で作った変数は保持しません。明示的に一度だけ実行する場合は `:exec` を使ってください。

### パッケージ管理

```sh
bloodpp new report
bloodpp pkg -C report add csv --dry-run
bloodpp pkg -C report add csv
bloodpp pkg -C report info csv
bloodpp pkg -C report why csv
bloodpp pkg -C report lock --offline
bloodpp pkg -C report fetch --offline
bloodpp check report
```

`pkg` は公式 Blood の依存解決を使い、元の `package.blood` と `package.lock` を更新します。`update` と `remove` も利用できます。新規ワークスペースは `bloodpp new my-workspace --workspace` で作成し、メンバーを `packages/` の下に作成します。ローカルの Blood++ パッケージは同じ `workspace.blood` のメンバーにし、ワークスペースのルートからビルドします。Git 経由で配布するライブラリは `bloodpp pkg -C mylib export ../mylib-blood` で通常の Blood に変換してから公開してください。[詳しいコマンドと使用例](docs/cli.md#package-management)も参照できます。

## エディタ連携

[リリース](https://github.com/nktkt/bloodpp/releases/tag/v0.2.0)の `bloodpp-0.2.0.vsix` を VS Code の「VSIX からインストール」で選びます。`bloodpp` を `PATH` に置くか、設定の `bloodpp.executablePath` に絶対パスを指定してください。公式 Blood の場所は `bloodpp.bloodPath` で指定できます。

編集中の型・所有権・エフェクトのエラー表示、定義ジャンプ（F12）、参照検索、ローカル変数や引数の名前変更（F2）、ドキュメントのフォーマットに対応します。名前変更時は同名の別変数、コメント、文字列の本文を保持します。コマンドパレットの **Blood++: Show Generated Blood** で変換結果を横に表示できます。ほかの LSP 対応エディタでは `bloodpp lsp` を標準入出力で起動します。公式 Blood がない場合は `bloodpp.typeCheck` を無効にするか、`bloodpp lsp --syntax-only` を使えます。

## ライセンス

[MIT](LICENSE) © 2026 nktkt
