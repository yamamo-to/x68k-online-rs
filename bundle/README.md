# 同梱ソフトウェア / Bundled software

`BUNDLE=1 ./dist.sh` で公開用サイトに同梱するファイルです。ここにあるファイルには x68k-online-rs 本体の利用条件（`LICENSE`）ではなく、それぞれの条件が適用されます。
These files are included in the site built with `BUNDLE=1 ./dist.sh`. Each is under its own terms, not the `LICENSE` of x68k-online-rs.

## sharp/

シャープ株式会社、株式会社ハドソン、株式会社計測技研、株式会社アクセス、株式会社アイエヌシーのご好意により、@nifty シャープ・プロダクツ・ユーザーズ・フォーラムで無償公開されたソフトウェアです。
[X68000 LIBRARY](http://retropc.net/x68000/software/sharp/) で配布されているアーカイブを無改変で収録しています。
Software released free of charge on the @nifty Sharp Products Users' Forum by courtesy of Sharp, Hudson, Keisoku Giken, ACCESS and INC. The archives distributed by X68000 LIBRARY are included unmodified.

- `X68BIOSE.LZH`: IPL ROM 1.0
- `HUMN302I.LZH`: Human68k 3.02
- `SXWN311I.LZH`, `SXWN312I.LZH`, `SXWN313I.LZH`, `SXWN315I.LZH`, `SXWN316I.LZH`: SX-WINDOW ver3.1
- `XC2101I.LZH`, `XC2102I.LZH`, `XC2103I.LZH`: C Compiler PRO-68K ver2.1 (XC)

[許諾条件](sharp/license.txt)（Shift_JIS、各アーカイブ内の `許諾条件.txt` と同一）に従ってください。無償配布に限られ、営利目的の行為は禁止されています。IPL ROM の解析と改変は認められていません。
Follow the [terms](sharp/license.txt) (Japanese, Shift_JIS, identical to the copy inside each archive). Distribution must be free of charge and any for-profit use is prohibited. The IPL ROM may not be analyzed or modified.

## fonts/

再配布が認められたフォントから作った代替フォントです。実機の CGROM は含みません。出典とライセンスは [fonts/LICENSE.txt](fonts/LICENSE.txt) にあります。
Replacement fonts made from freely redistributable fonts. No real CGROM is included. See [fonts/LICENSE.txt](fonts/LICENSE.txt).

## netbsd/

[NetBSD/x68k 10.2](https://cdn.netbsd.org/pub/NetBSD/NetBSD-10.2/x68k/binary/) の公式 GENERIC カーネル（`netbsd-GENERIC.gz`）と、公式配布セットから構築した最小 X11 ルートディスク（`netbsd-x11.hds.gz`）です。BSD ライセンスで配布されています。詳細は [netbsd/LICENSE.txt](netbsd/LICENSE.txt) にあります。
Official NetBSD/x68k 10.2 GENERIC kernel (`netbsd-GENERIC.gz`) and a minimal X11 root disk image (`netbsd-x11.hds.gz`) built from the official binary sets, distributed under the BSD license. See [netbsd/LICENSE.txt](netbsd/LICENSE.txt).

## linux/

[yunkya2/linux-x68k](https://github.com/yunkya2/linux-x68k) で配布されている MC68000 向け uClinux リリースアーカイブ（`linux-x68k-20260906.zip`）を無改変で収録しています。詳細は [linux/LICENSE.txt](linux/LICENSE.txt) にあります。
Unmodified uClinux release archive (`linux-x68k-20260906.zip`) from [yunkya2/linux-x68k](https://github.com/yunkya2/linux-x68k). See [linux/LICENSE.txt](linux/LICENSE.txt).

## covers/

一覧に表示する画面写真です。
Screenshots shown in the list.

## SHA256SUMS

ここに記録したファイルだけを配布します。内容が変わるとテストとビルドが失敗します。
Only the files recorded here are distributed. Tests and builds fail if anything differs.
