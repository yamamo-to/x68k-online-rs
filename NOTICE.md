# 出典とライセンス / Credits and licenses

x68k-online-rs の利用条件は [LICENSE](LICENSE) にあります。非商用に限り、無償で利用・改変・再配布できます。
The terms for x68k-online-rs are in [LICENSE](LICENSE). It may be used, modified and redistributed free of charge for non-commercial purposes only.

## エミュレータ本体 / Emulator core

`core/` は 2026 年に [libretro/px68k-libretro](https://github.com/libretro/px68k-libretro)（コミット `45dfd4005434d1199b01fb74a5371ec9bc513164`）の C/C++ のコードを Rust に移植したものです。各ファイルの先頭に移植元を記しています。
`core/` was ported in 2026 from the C/C++ code of libretro/px68k-libretro (commit `45dfd4005434d1199b01fb74a5371ec9bc513164`) to Rust. Each file names its origin at the top.

- **WinX68k（けろぴー / Keropi）** (c) 2000,01 Kenjo（けんじょ） — http://retropc.net/kenjo/
  商用利用をしない限り改変が自由とされています。原文は [licenses/kero_src.txt](licenses/kero_src.txt)（Shift_JIS）です。
  Modification is free as long as there is no commercial use. The original terms are in licenses/kero_src.txt (Japanese, Shift_JIS).
- **xkeropi** Copyright (c) 2003,2008 NONAKA Kimihiro
  `keyboard.c`、`windraw.c`、`dswin.c` に由来する部分には BSD ライセンスが適用されます。
  Parts derived from keyboard.c, windraw.c and dswin.c are under the BSD license: [licenses/xkeropi-bsd.txt](licenses/xkeropi-bsd.txt)
- **PX68K** by hissorii — https://github.com/hissorii/px68k
- **px68k-libretro** by the libretro contributors — https://github.com/libretro/px68k-libretro

px68k-libretro には GPL-2.0 の文書が付属していますが、GPL の表記があるのは CPU コア（c68k、cyclone）とステート保存の補助コードで、x68k-online-rs はこれらを移植していません。WinX68k と fmgen の非商用の条件に従い、x68k-online-rs は独自の利用条件で配布します。
px68k-libretro ships a GPL-2.0 text, but GPL notices appear only on its CPU cores (c68k, cyclone) and save-state helper, none of which x68k-online-rs ports. Following the non-commercial terms of WinX68k and fmgen, x68k-online-rs is distributed under its own terms.

## FM 音源 / FM synthesis

FM Sound Generator with OPN/OPM interface (fmgen)
Copyright (C) by cisc 1998, 2003

原文の利用条件（無改変、EUC-JP）/ Original terms, unmodified (EUC-JP): [licenses/fmgen-readme.txt](licenses/fmgen-readme.txt)

改変内容 / Changes made in 2026:

- `fmgen.cpp`、`opm.cpp`、`fmtimer.cpp` を C++ から Rust に移植しました（`core/src/fm.rs`、`core/src/sound.rs`）。
  Translated fmgen.cpp, opm.cpp and fmtimer.cpp from C++ to Rust.
- OPM（YM2151）に関係する部分だけを残し、OPN 系と PSG の部分は省きました。
  Kept only the OPM (YM2151) parts and dropped the OPN family and PSG.
- 出力を 44100Hz に固定し、表は起動時に一度だけ作るようにしました。
  Fixed the output rate at 44100 Hz and build the tables once.
- 内部状態をステートとして保存・復元できるようにしました。
  Made the internal state serializable for save states.
- 音を出していない間もエンベロープを進める処理を加えました。
  Added a path that advances envelopes while output is muted.

## Rust ライブラリ / Rust libraries

ビルドしたコアには次のライブラリが含まれます。いずれも MIT ライセンスで利用しています。
The built core includes these libraries, used under the MIT license: [licenses/rust-crates.txt](licenses/rust-crates.txt)

- [m68k](https://github.com/benletchford/m68k-rs) Copyright (c) 2026 Ben Letchford
- [bincode](https://github.com/servo/bincode) Copyright (c) 2014 Ty Overby
- [serde](https://github.com/serde-rs/serde)
- [serde-big-array](https://github.com/est31/serde-big-array)

## ROM とソフトウェア / ROMs and software

`bundle/sharp/` の IPL ROM 1.0、Human68k 3.02、SX-WINDOW ver3.1、C Compiler PRO-68K ver2.1（XC）は、シャープ株式会社、株式会社ハドソン、株式会社計測技研、株式会社アクセス、株式会社アイエヌシーのご好意により、@nifty シャープ・プロダクツ・ユーザーズ・フォーラムで無償公開されたソフトウェアです。[X68000 LIBRARY](http://retropc.net/x68000/software/sharp/) で配布されているアーカイブを無改変で収録しています。著作権は権利各社に帰属し、[許諾条件](bundle/sharp/license.txt)（Shift_JIS）が適用されます。
IPL ROM 1.0, Human68k 3.02, SX-WINDOW ver3.1 and C Compiler PRO-68K ver2.1 (XC) in `bundle/sharp/` were released free of charge on the @nifty Sharp Products Users' Forum by courtesy of Sharp, Hudson, Keisoku Giken, ACCESS and INC. The archives from X68000 LIBRARY are included unmodified. Copyright remains with the rights holders and their terms (Japanese, Shift_JIS) apply.

`bundle/fonts/` は、東雲フォント、KHドットフォント（SIL Open Font License 1.1）、k8x12、美咲フォント、font8x8 から作った代替フォントです。出典とライセンスは [bundle/fonts/LICENSE.txt](bundle/fonts/LICENSE.txt) にあります。
`bundle/fonts/` holds replacement fonts made from the Shinonome fonts, the KH Dot Font (SIL Open Font License 1.1), k8x12, the Misaki font and font8x8. See bundle/fonts/LICENSE.txt.

`bundle/netbsd/` は [NetBSD/x68k 10.2](https://www.netbsd.org/ports/x68k/) の公式 GENERIC カーネル（`netbsd-GENERIC.gz`）と、公式配布セットから構築した最小 X11 ルートディスク（`netbsd-x11.hds.gz`）です。BSD ライセンスで配布されています。詳細は [bundle/netbsd/LICENSE.txt](bundle/netbsd/LICENSE.txt) にあります。
`bundle/netbsd/` holds the official NetBSD/x68k 10.2 GENERIC kernel (`netbsd-GENERIC.gz`) and a minimal X11 root disk image (`netbsd-x11.hds.gz`) assembled from the official binary sets, distributed under the BSD license. See bundle/netbsd/LICENSE.txt.

`bundle/linux/` は [yunkya2/linux-x68k](https://github.com/yunkya2/linux-x68k) のリリースアーカイブ（`linux-x68k-20260906.zip`、Linux カーネル・BusyBox は GPL-2.0、uClibc は LGPL-2.1）を無改変で収録しています。詳細は [bundle/linux/LICENSE.txt](bundle/linux/LICENSE.txt) にあります。
`bundle/linux/` holds the unmodified release archive (`linux-x68k-20260906.zip`) from [yunkya2/linux-x68k](https://github.com/yunkya2/linux-x68k) (Linux kernel and BusyBox under GPL-2.0, uClibc under LGPL-2.1). See bundle/linux/LICENSE.txt.

実機の CGROM と市販ゲームのディスクは含まれていません。利用者が正当に入手したものを使ってください。
No real CGROM and no commercial game disks are included. Please use copies you obtained legitimately.

X68000 はシャープ株式会社の商標または製品名です。x68k-online-rs はシャープ株式会社とは関係ありません。
X68000 is a trademark or product name of Sharp Corporation. x68k-online-rs is not affiliated with Sharp Corporation.
