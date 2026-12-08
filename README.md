# My Band Practice

バンド練習用のプライベートな音楽プレイヤー。曲をボーカル / ドラム / ベース / その他の 4 つのステムに分けて、聞きたいパートだけをミックスしながら、歌詞とコードを追いかけて練習します。Rust で書いた共通の再生エンジンを、Windows は GPUI クライアント、Android は Kotlin + Jetpack Compose のアプリで共有しています。

![My Band Practice — Windows クライアントと Android アプリ](docs/hero.webp)

> スクリーンショットは架空のバンドのデモ曲 (合成音と書き下ろしの歌詞) で撮っています。デモ曲は `docs/src/make-demo-library.py` で作れます。

## できること

- **ステムミキサー** — 4 ステムそれぞれの音量とミュート。Windows はソロ、マスター、L/R メーター、コンプレッサーと常時有効なピークリミッターも備えます。
- **波形と A-B ループ** (Android) — 波形をドラッグしてシーク、`IN` / `OUT` で区間をループ。マークに名前を付けてスタンザに紐付け、練習の目印にします (`practice.json`)。
- **歌詞** — `lyrics.md` のスタンザを再生位置に合わせて追従・ハイライト。スタンザを長押しすると、その位置へのマークの追加や編集が開きます。
- **コード表** — `chords.json` をリードシート風に表示。Android はローマ数字・ケイデンス・和声機能ごとの配色、Windows は 2 小節ずつのシンプルな表。どちらも再生中の小節の行が先頭に来るように追従し (手でスクロールすると 3.5 秒は離れておきます)、タップでその位置へシークでき、ピッチシフターに合わせて移調します。
- **速度とピッチ** — 速度を変えても音程は変わりません (Android は 0.5–1.5×、Windows は 5% 刻み)。ピッチは ±12 半音で独立に動きます。
- **セットリスト** — `setlists/*.json`。並べ替え、順送り / シャッフル (Windows) / リピート。
- **端末間の同期** — 同じ Wi-Fi 上で QR コードを読み取るだけ。曲のチャンクとセットリストを WebRTC で直接送り、SHA-256 で検証します。受信側のマークは上書きしません。
- **バックグラウンド再生** (Android) — フォアグラウンドサービスと `MediaSession` で通知・ロック画面から操作。一時的な割り込み (着信など) が終わったら止まった位置から再開します。

<p>
<img src="docs/android-library.webp" alt="ライブラリ" width="32.5%">
<img src="docs/android-player.webp" alt="プレイヤーと歌詞" width="32.5%">
<img src="docs/android-mixer.webp" alt="ミキサー" width="32.5%">
</p>

<p>
<img src="docs/android-loop.webp" alt="A-B ループ" width="32.5%">
<img src="docs/android-chords.webp" alt="コード表" width="32.5%">
<img src="docs/android-marks.webp" alt="マークの編集" width="32.5%">
</p>

## アーキテクチャ

![アーキテクチャ](docs/architecture.webp)

| | Windows (`client-v2/windows`) | Android (`client-v2/android`) |
|---|---|---|
| UI | GPUI (Rust) | Kotlin + Jetpack Compose (Material3) |
| コアへの接続 | パス依存で直接リンク | `libmbp_ffi.so` — UniFFI (制御) と生 JNI (PCM・位置) |
| 音声出力 | cpal → コンプレッサー → リミッター | AudioTrack 48 kHz、1024 フレームごとにコアからプル |
| マーク / ループ | — | あり (`practice.json`) |
| Sync | 送信。QR を表示し、応答コードを貼り付け / 画像から読み取り | 送受信。カメラで QR を読む |

Android の再生ヘッドは 1 秒に 10 回、再 compose なしで描画フェーズだけを更新し、止まっている間はオーディオスレッドもポーリングしません。

## ライブラリを作る

![1 曲ができるまで](docs/pipeline.webp)

```powershell
uv sync                                     # Python 3.12+。pyproject.toml は Intel Arc (XPU) 向け
Copy-Item config.example.yaml config.yaml   # 歌詞の取得先を書く
```

`yt-dlp` と `ffmpeg` / `ffprobe` を PATH に置いてください。NVIDIA / AMD ROCm の GPU では `pyproject.toml` の `[tool.uv.sources]` の torch インデックスを `cu128` / `rocm` に置き換えます。分離モデルのチェックポイントと `tools/` は初回実行時に自動でダウンロードされ (Git の外)、**1 曲ずつ直列に**処理してください。

## 起動する

### Windows

Rust (MSVC ツールチェーン) と、Visual Studio Build Tools の「C++ によるデスクトップ開発」が必要です。

```powershell
.\dev.ps1                                  # メニューを表示 (Enter で Windows クライアント)
.\dev.ps1 -Library "D:\Music\songs"        # ライブラリを指定して起動 (次回から既定)
cargo build --release --locked --manifest-path client-v2/Cargo.toml -p mbp-windows
                                           # 実行ファイルは client-v2\target\release\mbp-windows.exe
```

スペースで再生・一時停止、`←` `→` で ±5 秒、`Ctrl+O` でライブラリを選択、`Esc` でオーバーレイを閉じます。

サイドバー下部から音声の出力先を選べます。ASIO を使う場合は、`CPAL_ASIO_DIR` に Steinberg ASIO SDK のパスを設定し、上のビルドコマンドに `--features asio` を追加します。

<p>
<img src="docs/windows-chords.webp" alt="Windows クライアント: ミュート、ピッチ +2、移調されたコード表" width="64%">
<img src="docs/windows-playlists.webp" alt="Windows クライアント: プレイリスト" width="32.5%">
</p>

### Android (8.0 以上)

`adb`、Android NDK 28.2、JDK 17 以上と、rustup の `aarch64-linux-android` / `x86_64-linux-android` ターゲットが必要です。

```powershell
.\dev.ps1 -Android Both -Build Release                  # アプリを入れて、曲も転送
client-v2\deploy-android.ps1 -Mode Songs -Songs a,b     # 曲を選んで転送だけ
client-v2\deploy-android.ps1 -DryRun                    # 何が転送されるかの確認
```

`build-android.ps1` が Rust コアをクロスコンパイルし、Kotlin バインディングを更新します (Rust 側を変えていなければ `-SkipNative` で省略できます)。Release ビルドは R8 で縮小され (DEX が 23 MB から 3.5 MB になります。名前で探される JNI 側のクラスは `app/proguard-rules.pro` に挙げてあります)、デバッグキーで署名し、インストール後に全体を事前コンパイルするので軽く動きます。端末に Release があるときは、転送の間だけデバッグビルドに差し替えます (曲もマークも消えません)。

<p>
<img src="docs/android-setlists.webp" alt="セットリストの管理" width="32.5%">
<img src="docs/android-sync.webp" alt="Sync: 接続コードの QR" width="32.5%">
</p>

通知とロック画面にも前の曲 / 再生・一時停止 / 次の曲が出ます。

<img src="docs/android-notification.webp" alt="メディア通知" width="360">

### 確認

```powershell
cargo test --locked --manifest-path client-v2/Cargo.toml
cargo run --locked --manifest-path client-v2/Cargo.toml -p mbp-play -- --check songs/<slug>
client-v2\android\gradlew testDebugUnitTest
```

`mbp-play --check` はチャンクのデコードを ffmpeg と突き合わせ、ミックスの線形性とシークを確かめます (PATH に ffmpeg が必要)。

## エージェントに頼むとき

![エージェントに頼むとき — 私的複製の手順とルール](docs/agent-guide.webp)

## ディレクトリ

```text
client-v2/
  core/       mbp-core      共通再生エンジン (チャンク・ミックス・速度・ピッチ)
  ffi/        mbp-ffi       UniFFI + JNI をまとめた libmbp_ffi.so
  windows/    mbp-windows   GPUI クライアント
  host/       mbp-play      ターミナルプレイヤー (--check)
  android/    Kotlin + Compose アプリ
  build-android.ps1 / deploy-android.ps1
bin/          ライブラリを作る Python スクリプト
dev.ps1       開発ランチャー (Windows クライアントの起動、Android へのデプロイ)
songs/ setlists/   ライブラリ (Git の外)
docs/         README 用の画像。図は docs/src/ がソースで、render.ps1 で再描画できます
```

## 免責

- 音源の取得・分離・歌詞の各ツールと、そこでできる音源・ステム・歌詞は、個人またはバンド内の私的練習のための複製 (著作権法第 30 条) だけを目的にしています。`songs/` 以下を Git にコミットしたり、公開・再配布したりしないでください。
- 各サービスの利用規約と `robots.txt` を確認し、歌詞の取得は `polite_delay_seconds` を守って行ってください。違法にアップロードされたコンテンツからは取得しないでください。
- 本ツールの使用によって生じたトラブルについて、開発者は責任を負いません。

## 関連記事

- [YouTube音源をボーカル除去・ステム分離してバンド練習用プレイヤーを作った](https://oto-nari.com/posts/my-band-practice/)

## ライセンス

[MIT License](LICENSE)
