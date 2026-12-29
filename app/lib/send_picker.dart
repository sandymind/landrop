import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'main.dart';

/// Pilih file yang akan dikirim dari TV. Banyak TV tidak punya pemilih file bawaan, jadi
/// LanDrop punya sendiri, dan semuanya bisa dipakai dengan remote:
/// OK = buka folder / centang file, kanan = tombol Kirim, BACK = naik satu folder.
/// Mengembalikan daftar {uri, name, size} (bentuknya sama dengan hasil 'pick' dan 'shared').
class SendPicker extends StatefulWidget {
  final String saveDir;
  final bool allFiles;
  const SendPicker({super.key, required this.saveDir, required this.allFiles});

  @override
  State<SendPicker> createState() => _SendPickerState();
}

class _SendPickerState extends State<SendPicker> {
  static const _rowHeight = 72.0;

  /// null = daftar penyimpanan
  String? path;
  String? root;
  List items = [];
  bool loading = true;
  bool unreadable = false;

  /// path → item; tetap tersimpan saat pindah folder
  final selected = <String, Map>{};

  int _seq = 0;
  int _focusIndex = 0;
  FocusNode _target = FocusNode();
  ScrollController _scroll = ScrollController();
  final _sendFocus = FocusNode();
  final _folderFocus = FocusNode();
  FocusNode? _lastRow;

  @override
  void initState() {
    super.initState();
    _load(null);
  }

  @override
  void dispose() {
    _target.dispose();
    _scroll.dispose();
    _sendFocus.dispose();
    _folderFocus.dispose();
    super.dispose();
  }

  /// Dari baris mana pun, kanan selalu ke tombol Kirim (atau Kirim folder ini), bukan tombol terdekat.
  KeyEventResult _listKey(FocusNode _, KeyEvent e) {
    if (e is KeyUpEvent || e.logicalKey != LogicalKeyboardKey.arrowRight) return KeyEventResult.ignored;
    if (selected.isNotEmpty || _canSendFolder) {
      _lastRow = FocusManager.instance.primaryFocus;
      (selected.isNotEmpty ? _sendFocus : _folderFocus).requestFocus();
    }
    return KeyEventResult.handled;
  }

  /// Kiri dari tombol: kembali ke baris terakhir.
  KeyEventResult _sideKey(FocusNode _, KeyEvent e) {
    if (e is KeyUpEvent || e.logicalKey != LogicalKeyboardKey.arrowLeft) return KeyEventResult.ignored;
    final row = _lastRow;
    if (row == null || row.context?.mounted != true) return KeyEventResult.ignored;
    row.requestFocus();
    return KeyEventResult.handled;
  }

  /// [from]: folder yang baru ditinggalkan, supaya fokus kembali ke barisnya.
  Future<void> _load(String? p, {String? from}) async {
    final seq = ++_seq;
    setState(() => loading = true);
    String? r;
    try {
      r = p == null ? await core.invokeMethod<String>('volumes') : await core.invokeMethod<String>('files', {'path': p});
    } catch (_) {
      r = null;
    }
    if (!mounted || seq != _seq) return;
    final list = r == null ? [] : jsonDecode(r) as List;
    if (p == null && widget.saveDir.isNotEmpty) {
      list.insert(0, {'path': widget.saveDir, 'label': tr('Received files', 'File yang diterima'), 'received': true});
    }
    final i = from == null ? 0 : list.indexWhere((it) => it['path'] == from);
    final oldTarget = _target;
    final oldScroll = _scroll;
    setState(() {
      path = p;
      if (p == null) root = null;
      items = list;
      unreadable = r == null;
      loading = false;
      _focusIndex = i < 0 ? 0 : i;
      _target = FocusNode();
      _lastRow = null;
      _scroll = ScrollController(initialScrollOffset: (_focusIndex - 2).clamp(0, 1 << 30) * _rowHeight);
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      oldTarget.dispose();
      oldScroll.dispose();
      if (mounted && seq == _seq && items.isNotEmpty) _target.requestFocus();
    });
  }

  void _up() {
    if (path == null) return;
    final here = path!;
    if (here == root) {
      _load(null, from: here);
    } else {
      _load(here.substring(0, here.lastIndexOf('/')), from: here);
    }
  }

  void _tap(Map it) {
    final p = it['path'] as String;
    if (path == null) {
      root = p;
      _load(p);
    } else if (it['dir'] == true) {
      _load(p);
    } else {
      setState(() => selected.containsKey(p) ? selected.remove(p) : selected[p] = it);
    }
  }

  /// Folder yang sedang dibuka; bukan seluruh memori TV atau flashdisk.
  bool get _canSendFolder => path != null && !unreadable && !loading && (path != root || path == widget.saveDir);

  void _sendFolder() => Navigator.pop(context, [
        {'uri': Uri.file(path!, windows: false).toString(), 'name': path!.substring(path!.lastIndexOf('/') + 1), 'dir': true}
      ]);

  void _send() => Navigator.pop(context, [
        for (final e in selected.entries) {'uri': Uri.file(e.key, windows: false).toString(), 'name': e.value['name'], 'size': e.value['size']}
      ]);

  IconData _icon(Map it) {
    if (path == null) return it['received'] == true ? Icons.download_done : it['removable'] == true ? Icons.usb : Icons.tv;
    if (it['dir'] == true) return Icons.folder;
    final mime = '${it['mime']}';
    if (mime.startsWith('video/')) return Icons.movie_outlined;
    if (mime.startsWith('image/')) return Icons.image_outlined;
    if (mime.startsWith('audio/')) return Icons.music_note_outlined;
    return Icons.insert_drive_file_outlined;
  }

  String _subtitle(Map it) {
    if (it['received'] == true) return '${it['path']}';
    if (path == null) return '${tr('free', 'sisa')} ${fmtSize(it['free'] as num)} / ${fmtSize(it['total'] as num)}';
    if (it['dir'] == true) return tr('Folder', 'Folder');
    return '${fmtSize(it['size'] as num)} · ${fmtTime(it['ts'] as int)}';
  }

  Widget _row(int i) {
    final it = items[i] as Map;
    final isFile = path != null && it['dir'] != true;
    final on = isFile && selected.containsKey(it['path']);
    return ListTile(
      focusNode: i == _focusIndex ? _target : null,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      leading: Icon(_icon(it), size: 28, color: on ? accent : null),
      title: Text('${it[path == null ? 'label' : 'name']}', maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 18)),
      subtitle: Text(_subtitle(it), maxLines: 1, overflow: TextOverflow.ellipsis, style: const TextStyle(color: muted)),
      trailing: isFile
          ? Icon(on ? Icons.check_box : Icons.check_box_outline_blank, color: on ? accent : muted)
          : const Icon(Icons.chevron_right, color: muted),
      onTap: () => _tap(it),
    );
  }

  Widget _list() {
    if (loading && items.isEmpty) return const Center(child: CircularProgressIndicator());
    if (items.isEmpty) {
      return Center(
        child: Text(
            unreadable
                ? tr('This folder cannot be read (flash drive unplugged?)', 'Folder ini tidak bisa dibaca (flashdisk dicabut?)')
                : tr('This folder is empty', 'Folder ini kosong'),
            style: const TextStyle(color: muted, fontSize: 18)),
      );
    }
    return ListView.builder(
      key: ValueKey(_seq),
      controller: _scroll,
      itemExtent: _rowHeight,
      itemCount: items.length,
      itemBuilder: (_, i) => _row(i),
    );
  }

  Widget _side() {
    final total = selected.values.fold<num>(0, (a, f) => a + (f['size'] as num));
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      Text(selected.isEmpty ? tr('No files selected', 'Belum ada file dipilih') : tr('${selected.length} selected', '${selected.length} file dipilih'),
          style: const TextStyle(fontSize: 18, fontWeight: FontWeight.bold)),
      const SizedBox(height: 4),
      Text(selected.isEmpty ? tr('Press OK on a file to select it', 'Tekan OK pada file untuk memilih') : fmtSize(total),
          style: const TextStyle(color: muted, fontSize: 14, height: 1.35)),
      const SizedBox(height: 16),
      FilledButton.icon(
        focusNode: _sendFocus,
        onPressed: selected.isEmpty ? null : _send,
        icon: const Icon(Icons.send),
        label: Text(tr('Send', 'Kirim')),
      ),
      if (selected.isEmpty && _canSendFolder) ...[
        const SizedBox(height: 8),
        OutlinedButton.icon(
          focusNode: _folderFocus,
          onPressed: _sendFolder,
          icon: const Icon(Icons.folder_outlined),
          label: Text(tr('Send this folder', 'Kirim folder ini')),
        ),
      ],
      if (selected.isNotEmpty) ...[
        const SizedBox(height: 8),
        OutlinedButton(onPressed: () {
          setState(selected.clear);
          (_lastRow?.context?.mounted == true ? _lastRow! : _target).requestFocus();
        }, child: Text(tr('Clear selection', 'Batal pilih'))),
      ],
      if (!widget.allFiles) ...[
        const SizedBox(height: 16),
        Text(
            tr('Some files may be missing: LanDrop does not have "All files access" (see Settings).',
                'Sebagian file mungkin tidak tampil: LanDrop belum punya izin "Akses semua file" (lihat Pengaturan).'),
            style: TextStyle(color: Colors.orange.shade200, fontSize: 13, height: 1.35)),
      ],
    ]);
  }

  @override
  Widget build(BuildContext context) {
    return PopScope(
      canPop: path == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) _up();
      },
      child: Scaffold(
        appBar: AppBar(
          backgroundColor: bg,
          automaticallyImplyLeading: false,
          title: Text(path ?? tr('Send files from…', 'Kirim file dari…'), style: const TextStyle(fontSize: 20)),
        ),
        body: Padding(
          padding: const EdgeInsets.fromLTRB(28, 4, 28, 12),
          child: Row(crossAxisAlignment: CrossAxisAlignment.start, children: [
            Expanded(child: Focus(canRequestFocus: false, skipTraversal: true, onKeyEvent: _listKey, child: _list())),
            const SizedBox(width: 24),
            SizedBox(
              width: 220,
              child: Focus(canRequestFocus: false, skipTraversal: true, onKeyEvent: _sideKey, child: _side()),
            ),
          ]),
        ),
      ),
    );
  }
}
