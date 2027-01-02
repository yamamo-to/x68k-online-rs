// Bridges emulator core + media state to the save-states panel.

import { tr } from './i18n.js';
import { store } from './store.js';
import { digest } from './files.js';
import { isBlankKey, blankDisk } from './media.js';
import { el } from './ui.js';

const stateErrors = () => [
  '',
  tr('対応していない形式のステートです'),
  tr('別の IPL ROM で保存されたステートです'),
  tr('ステートが壊れているか、古い版で保存されています'),
  tr('保存したときと同じハードディスクを接続してください'),
];

/**
 * host: { core, stage, output, canvas, game, media, input, audio, draw, notify }
 */
export function createStateHost(host) {
  const { media, canvas } = host;
  const { disks, mounted, mountedScsi, swapWait } = media;
  const game = host.game();
  const first = media.set.find((d) => !d.blank) ?? media.set[0] ?? disks[0];
  const hddKeys = () => [...mounted, ...mountedScsi].filter(Boolean).map((h) => h.key).join('+');

  return {
    group: media.hasHdd()
      ? (game ? `game:${game.id}/${hddKeys()}` : hddKeys())
      : game ? `game:${game.id}` : first?.key ?? 'none',
    title: game?.title ?? ([...mounted, ...mountedScsi].find(Boolean) ?? first)?.name.replace(/\.[^.]+$/, '') ?? 'x68000',
    done: host.notify,
    capture() {
      media.flushDisks();
      for (const d of [0, 1]) if (swapWait[d]) media.mount(d);
      const t = el('canvas', { width: 192, height: 144 });
      t.getContext('2d').drawImage(canvas, 0, 0, 192, 144);
      return {
        meta: {
          game: game?.id ?? null,
          disks: disks.map((k) => k && { key: k.key, name: k.name }),
          hdds: mounted.map((h) => h && { key: h.key, name: h.name }),
          scsis: mountedScsi.map((h) => h && { key: h.key, name: h.name }),
          ...(mounted[0] && { hdd: { key: mounted[0].key, name: mounted[0].name } }),
        },
        core: host.output(host.core().x68k_save_state()),
        thumb: t.toDataURL('image/jpeg', 0.8),
      };
    },
    async restore(meta, core) {
      await media.flushDisks();
      // Hard disks created here start out identical, so compare their keys.
      const want = meta.hdds ?? Array.from({ length: mounted.length }, (_, i) => i ? null : meta.hdd ?? null);
      for (let i = 0; i < mounted.length; i++) {
        if ((want[i]?.key ?? null) !== (mounted[i]?.key ?? null)) {
          throw new Error(want[i]
            ? tr('先にハードディスク {0} を接続してください', String(want[i].name))
            : tr('このステートを読み込むには、ハードディスクを外してください'));
        }
      }
      const wantScsi = meta.scsis ?? Array(mountedScsi.length).fill(null);
      for (let i = 0; i < mountedScsi.length; i++) {
        if ((wantScsi[i]?.key ?? null) !== (mountedScsi[i]?.key ?? null)) {
          throw new Error(wantScsi[i]
            ? tr('先に SCSI ディスク {0} を接続してください', String(wantScsi[i].name))
            : tr('このステートを読み込むには、SCSI ディスクを外してください'));
        }
      }
      const x = host.core();
      host.stage(core);
      const r = x.x68k_load_state();
      if (r) throw new Error(stateErrors()[r]);
      host.input.clear();
      host.audio().flush();
      const ops = [media.flushHdd()];
      for (const d of [0, 1]) {
        swapWait[d] = 0;
        disks[d] = null;
        if (x.x68k_has_disk(d)) {
          const bytes = host.output(x.x68k_export_disk(d, 0));
          const info = meta.disks?.[d] ?? { key: `file:${await digest(bytes)}`, name: `disk${d}.xdf` };
          let disk = media.set.find((k) => k.key === info.key);
          if (!disk) {
            const saved = await store.get('disks', info.key).catch(() => null);
            const key = String(info.key), name = String(info.name);
            disk = isBlankKey(key)
              ? blankDisk(key, { name, bytes: saved?.bytes ?? bytes, at: saved?.at })
              : { key, name, original: null, bytes: saved?.bytes ?? bytes, savedAt: saved?.at ?? 0 };
            if (disk.blank && !saved) ops.push(media.storeDisk(disk).catch(media.saveFailed));
            media.set.push(disk);
          }
          ops.push(media.persist(disk, bytes));
          disks[d] = disk;
        }
        media.showDrive(d);
      }
      host.draw();
      await Promise.all(ops);
    },
  };
}
