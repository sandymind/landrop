// Tampilan HP: daftar percakapan per perangkat + layar chat (seperti LanDrop di Windows).
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'folder_page.dart';
import 'main.dart';

IconData kindIcon(String? k) => k == 'tv' ? Icons.tv : k == 'phone' ? Icons.smartphone : Icons.laptop;

/// Satu percakapan = satu perangkat.
class Chat {
  final String id;
  final String name;
  final String host;
  final String kind;
  final bool online;
  final bool browserPhone; // HP lewat browser (scan QR): hanya bisa mengirim ke sini
  final Map? last;
  Chat(this.id, this.name, this.host, this.kind, this.online, this.browserPhone, this.last);
  int get lastTs => (last?['ts'] as int?) ?? 0;
}

List<Chat> buildChats(Store store) {
  final s = store.s;
  final peers = {for (final p in (s['peers'] as List?) ?? []) p['id'] as String: p as Map};
  final phones = ((s['phones'] as List?) ?? []).cast<String>().toSet();
  final last = <String, Map>{};
  final names = <String, String>{};
  for (final m in store.history) {
    final pid = '${m['peer'] ?? ''}';
    if (pid.isEmpty) continue;
    final prev = last[pid];
    if (prev == null || (m['ts'] as int) >= (prev['ts'] as int)) last[pid] = m as Map;
    if (m['from'] != null) names[pid] = '${m['from']}';
  }
  final ids = {...peers.keys, ...phones, ...last.keys};
  final out = <Chat>[];
  for (final id in ids) {
    final p = peers[id];
    final browser = id.startsWith('ph_');
    out.add(Chat(
      id,
      p?['name'] as String? ?? names[id] ?? (browser ? tr('Phone (browser)', 'HP (browser)') : id.substring(0, 8)),
      p?['host'] as String? ?? '',
      browser ? 'phone' : (p?['kind'] as String? ?? 'laptop'),
      p != null || phones.contains(id),
      browser,
      last[id],
    ));
  }
  out.sort((a, b) => a.online != b.online ? (a.online ? -1 : 1) : b.lastTs.compareTo(a.lastTs));
  return out;
}

String preview(Map m) {
  final out = m['dir'] == 'out';
  final body = m['type'] == 'file' ? '${isFolder(m) ? '📁' : '📎'} ${m['name']}' : '${m['text']}';
  return out ? '${tr('You', 'Kamu')}: $body' : body;
}

class Avatar extends StatelessWidget {
  final String kind;
  final bool online;
  final double size;
  const Avatar({super.key, required this.kind, required this.online, this.size = 44});

  @override
  Widget build(BuildContext context) => Stack(children: [
        Container(
          width: size,
          height: size,
          decoration: BoxDecoration(color: online ? accent.withValues(alpha: .25) : line, shape: BoxShape.circle),
          child: Icon(kindIcon(kind), size: size * .5, color: online ? Colors.white : muted),
        ),
        if (online)
          Positioned(
            right: 0,
            bottom: 0,
            child: Container(
              width: size * .3,
              height: size * .3,
              decoration: BoxDecoration(color: Colors.greenAccent.shade400, shape: BoxShape.circle, border: Border.all(color: bg, width: 2)),
            ),
          ),
      ]);
}

// ------------------------------------------------------------------ daftar percakapan
class ChatList extends StatelessWidget {
  final Store store;
  final void Function(Chat) onOpen;
  final void Function(Chat) onDelete; // tekan lama
  final VoidCallback onQr, onSettings, onAbout;
  const ChatList({super.key, required this.store, required this.onOpen, required this.onDelete, required this.onQr, required this.onSettings, required this.onAbout});

  @override
  Widget build(BuildContext context) {
    final s = store.s;
    final chats = buildChats(store);
    return Scaffold(
      appBar: AppBar(
        backgroundColor: panel,
        titleSpacing: 12,
        title: Row(children: [
          Image.asset('assets/icon.png', width: 28, height: 28),
          const SizedBox(width: 10),
          Expanded(
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
              const Text('LanDrop', style: TextStyle(fontSize: 18, fontWeight: FontWeight.bold)),
              Text('${s['name']}', style: const TextStyle(fontSize: 12, color: muted), overflow: TextOverflow.ellipsis),
            ]),
          ),
        ]),
        actions: [
          IconButton(tooltip: tr('Receive from a phone', 'Terima dari HP lain'), icon: const Icon(Icons.qr_code_2), onPressed: onQr),
          IconButton(tooltip: tr('Settings', 'Pengaturan'), icon: const Icon(Icons.settings_outlined), onPressed: onSettings),
          IconButton(tooltip: tr('About', 'Tentang'), icon: const Icon(Icons.info_outline), onPressed: onAbout),
        ],
      ),
      body: chats.isEmpty
          ? Center(
              child: Padding(
                padding: const EdgeInsets.all(32),
                child: Column(mainAxisSize: MainAxisSize.min, children: [
                  const SizedBox(width: 28, height: 28, child: CircularProgressIndicator(strokeWidth: 2.5)),
                  const SizedBox(height: 18),
                  Text(
                      tr('Looking for devices…\nOpen LanDrop on the laptop or TV, on the same Wi-Fi.',
                          'Mencari perangkat…\nBuka LanDrop di laptop atau TV, di Wi-Fi yang sama.'),
                      textAlign: TextAlign.center,
                      style: const TextStyle(color: muted, height: 1.5)),
                ]),
              ),
            )
          : ListView.separated(
              itemCount: chats.length + 1,
              separatorBuilder: (_, i) => i == chats.length - 1 ? const SizedBox() : const Divider(height: 1, indent: 76, color: line),
              itemBuilder: (c, i) {
                if (i == chats.length) {
                  return Padding(
                    padding: const EdgeInsets.fromLTRB(24, 20, 24, 24),
                    child: Text(tr('Tip: in the Gallery, choose Share → LanDrop.', 'Tips: di Galeri, pilih Bagikan → LanDrop.'),
                        textAlign: TextAlign.center, style: const TextStyle(color: muted, fontSize: 13)),
                  );
                }
                final ch = chats[i];
                final unread = ch.last != null && ch.last!['dir'] != 'out';
                return ListTile(
                  contentPadding: const EdgeInsets.symmetric(horizontal: 16, vertical: 4),
                  leading: Avatar(kind: ch.kind, online: ch.online),
                  title: Text(ch.name, overflow: TextOverflow.ellipsis, style: const TextStyle(fontWeight: FontWeight.w600)),
                  subtitle: Text(
                      ch.last != null ? preview(ch.last!) : (ch.online ? (ch.host.isEmpty ? tr('Online', 'Online') : ch.host) : tr('Offline', 'Offline')),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: unread ? Colors.white70 : muted, fontSize: 13)),
                  trailing: ch.last != null ? Text(fmtTime(ch.lastTs), style: const TextStyle(color: muted, fontSize: 12)) : null,
                  onTap: () => onOpen(ch),
                  onLongPress: ch.last == null ? null : () => onDelete(ch),
                );
              },
            ),
    );
  }
}

// ------------------------------------------------------------------ percakapan
class ChatPage extends StatefulWidget {
  final Store store;
  final String peerId;
  final Future<void> Function(String id) openFile;
  final Future<void> Function(Map m) deleteItem;
  final String initialText; // teks dari Bagikan → LanDrop, siap dikirim
  static String? current; // percakapan yang sedang terbuka (untuk notifikasi)
  const ChatPage({super.key, required this.store, required this.peerId, required this.openFile, required this.deleteItem, this.initialText = ''});

  @override
  State<ChatPage> createState() => _ChatPageState();
}

class _ChatPageState extends State<ChatPage> {
  late final input = TextEditingController(text: widget.initialText);
  Store get store => widget.store;

  @override
  void initState() {
    super.initState();
    ChatPage.current = widget.peerId;
    input.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    if (ChatPage.current == widget.peerId) ChatPage.current = null;
    input.dispose();
    super.dispose();
  }

  Chat get chat => buildChats(store).firstWhere((c) => c.id == widget.peerId,
      orElse: () => Chat(widget.peerId, '…', '', 'laptop', false, widget.peerId.startsWith('ph_'), null));

  Future<void> _sendText() async {
    final t = input.text.trim();
    if (t.isEmpty) return;
    input.clear();
    await core.invokeMethod('sendText', {'peer': widget.peerId, 'text': t});
  }

  Future<void> _attach() async {
    final List? files;
    if (widget.store.isPhone) {
      final kind = await _askKind();
      if (kind == null) return;
      if (kind == 'folder') return _sendFolder();
      final r = await core.invokeMethod<String>('pick');
      files = r == null ? null : jsonDecode(r) as List;
    } else {
      files = await pickTvFiles(context, widget.store);
    }
    if (files == null || files.isEmpty) return;
    await core.invokeMethod('send', {'peer': widget.peerId, 'uris': [for (final f in files) f['uri']]});
  }

  Future<String?> _askKind() => showModalBottomSheet<String>(
        context: context,
        backgroundColor: panel,
        builder: (c) => SafeArea(
          child: Column(mainAxisSize: MainAxisSize.min, children: [
            ListTile(
              leading: const Icon(Icons.insert_drive_file_outlined),
              title: Text(tr('Photos, videos, files', 'Foto, video, file')),
              onTap: () => Navigator.pop(c, 'files'),
            ),
            ListTile(
              leading: const Icon(Icons.folder_outlined),
              title: Text(tr('A whole folder', 'Satu folder')),
              onTap: () => Navigator.pop(c, 'folder'),
            ),
          ]),
        ),
      );

  /// Folder teratas dipilih di sini: pemilih Android tidak mengizinkan halaman utama memori, dan di
  /// sebagian HP (Infinix, Android 16) halaman itu malah tampil kosong. '' = lokasi lain.
  Future<String?> _askTop(List<String> dirs) => showModalBottomSheet<String>(
        context: context,
        backgroundColor: panel,
        showDragHandle: true,
        builder: (c) => SafeArea(
          child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
              child: Text(tr('Where is the folder?', 'Foldernya ada di mana?'), style: const TextStyle(fontSize: 17, fontWeight: FontWeight.bold)),
            ),
            Flexible(
              child: ListView(shrinkWrap: true, children: [
                for (final d in dirs)
                  ListTile(
                    leading: Icon(d == 'DCIM' ? Icons.photo_camera_outlined : Icons.folder_outlined),
                    title: Text(d == 'DCIM' ? tr('DCIM (camera)', 'DCIM (kamera)') : d),
                    onTap: () => Navigator.pop(c, d),
                  ),
                ListTile(
                  leading: const Icon(Icons.more_horiz),
                  title: Text(tr('Somewhere else (SD card, Drive…)', 'Lokasi lain (kartu SD, Drive…)')),
                  onTap: () => Navigator.pop(c, ''),
                ),
              ]),
            ),
          ]),
        ),
      );

  Future<void> _sendFolder() async {
    final dirs = await core.invokeListMethod<String>('topDirs') ?? [];
    if (!mounted) return;
    final top = dirs.isEmpty ? '' : await _askTop(dirs);
    if (top == null) return;
    final String? uri;
    try {
      uri = await core.invokeMethod<String>('pickFolder', {if (top.isNotEmpty) 'start': top});
    } on PlatformException {
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
            content: Text(tr('This device has no folder picker', 'Perangkat ini tidak punya pemilih folder'))));
      }
      return;
    }
    if (uri != null) await core.invokeMethod('send', {'peer': widget.peerId, 'uris': [uri]});
  }

  void _menu(Map m) {
    final isFile = m['type'] == 'file';
    final incoming = m['dir'] != 'out';
    showModalBottomSheet(
      context: context,
      backgroundColor: panel,
      builder: (c) => SafeArea(
        child: Column(mainAxisSize: MainAxisSize.min, children: [
          if (!isFile)
            ListTile(
              leading: const Icon(Icons.copy),
              title: Text(tr('Copy', 'Salin')),
              onTap: () {
                Clipboard.setData(ClipboardData(text: '${m['text']}'));
                Navigator.pop(c);
                ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(tr('Copied', 'Disalin'))));
              },
            ),
          if (isFile && incoming && m['status'] == 'received')
            ListTile(
              leading: const Icon(Icons.open_in_new),
              title: Text(tr('Open', 'Buka')),
              onTap: () {
                Navigator.pop(c);
                widget.openFile('${m['id']}');
              },
            ),
          if (active(m))
            ListTile(
              leading: const Icon(Icons.close),
              title: Text(tr('Cancel transfer', 'Batalkan transfer')),
              onTap: () {
                Navigator.pop(c);
                core.invokeMethod('cancel', {'id': m['id']});
              },
            )
          else ListTile(
            leading: const Icon(Icons.delete_outline),
            title: Text(incoming ? tr('Delete / block…', 'Hapus / blokir…') : tr('Delete…', 'Hapus…')),
            onTap: () {
              Navigator.pop(c);
              widget.deleteItem(m);
            },
          ),
        ]),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: store,
      builder: (context, _) {
        final ch = chat;
        // riwayat dari Kotlin: terbaru dulu → cocok dengan ListView terbalik (terbaru di bawah)
        final msgs = store.history.where((m) => m['peer'] == widget.peerId).toList();
        final running = msgs.where((m) => active(m as Map)).length;
        final canSend = ch.online && !ch.browserPhone;
        return Scaffold(
          appBar: AppBar(
            backgroundColor: panel,
            titleSpacing: 0,
            title: Row(children: [
              Avatar(kind: ch.kind, online: ch.online, size: 38),
              const SizedBox(width: 12),
              Expanded(
                child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
                  Text(ch.name, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 17)),
                  Text(
                      ch.online ? [tr('online', 'online'), if (ch.host.isNotEmpty) ch.host].join(' · ') : tr('offline', 'offline'),
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(fontSize: 12, color: ch.online ? Colors.greenAccent.shade200 : muted)),
                ]),
              ),
            ]),
          ),
          body: Column(children: [
            Expanded(
              child: msgs.isEmpty
                  ? Center(
                      child: Padding(
                        padding: const EdgeInsets.all(32),
                        child: Text(
                            canSend
                                ? tr('No messages yet.\nTap 📎 to send photos, videos, files or a folder.', 'Belum ada pesan.\nKetuk 📎 untuk kirim foto, video, file atau folder.')
                                : tr('No messages yet.', 'Belum ada pesan.'),
                            textAlign: TextAlign.center,
                            style: const TextStyle(color: muted, height: 1.5)),
                      ),
                    )
                  : ListView.builder(
                      reverse: true,
                      padding: const EdgeInsets.fromLTRB(10, 10, 10, 6),
                      itemCount: msgs.length,
                      itemBuilder: (c, i) {
                        final m = msgs[i] as Map;
                        final newer = i > 0 ? msgs[i - 1] as Map : null;
                        final gapAfter = newer != null && newer['dir'] != m['dir'];
                        return Padding(padding: EdgeInsets.only(top: 2, bottom: gapAfter ? 10 : 2), child: _bubble(m));
                      },
                    ),
            ),
            if (running > 1)
              Container(
                color: panel,
                padding: const EdgeInsets.fromLTRB(16, 0, 6, 0),
                child: Row(children: [
                  Expanded(
                      child: Text(tr('$running files in progress or waiting', '$running file berjalan atau menunggu'),
                          style: const TextStyle(color: muted, fontSize: 13))),
                  TextButton(
                    style: TextButton.styleFrom(foregroundColor: Colors.red.shade300),
                    onPressed: () => core.invokeMethod('cancelAll', {'peer': widget.peerId}),
                    child: Text(tr('Cancel all', 'Batalkan semua')),
                  ),
                ]),
              ),
            if (ch.browserPhone)
              _note(tr('This phone uses the browser: it can send to you, but files can\'t be sent to it from here.',
                  'HP ini memakai browser: bisa mengirim ke sini, tapi tidak bisa dikirimi file dari sini.'))
            else if (!ch.online)
              _note(tr('Offline. Open LanDrop on this device, on the same Wi-Fi.', 'Offline. Buka LanDrop di perangkat ini, di Wi-Fi yang sama.')),
            if (!ch.browserPhone) _composer(canSend),
          ]),
        );
      },
    );
  }

  Widget _note(String t) => Container(
        width: double.infinity,
        color: panel,
        padding: const EdgeInsets.fromLTRB(16, 10, 16, 10),
        child: Text(t, style: const TextStyle(color: muted, fontSize: 13)),
      );

  Widget _composer(bool enabled) => SafeArea(
        top: false,
        child: Container(
          color: panel,
          padding: const EdgeInsets.fromLTRB(6, 6, 6, 6),
          child: Row(crossAxisAlignment: CrossAxisAlignment.end, children: [
            IconButton(tooltip: tr('Send files', 'Kirim file'), onPressed: enabled ? _attach : null, icon: const Icon(Icons.attach_file)),
            Expanded(
              child: TextField(
                controller: input,
                autofocus: widget.initialText.isNotEmpty,
                enabled: enabled,
                minLines: 1,
                maxLines: 5,
                textCapitalization: TextCapitalization.sentences,
                decoration: InputDecoration(
                  hintText: tr('Message or link', 'Pesan atau link'),
                  filled: true,
                  fillColor: bg,
                  isDense: true,
                  contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 11),
                  border: OutlineInputBorder(borderRadius: BorderRadius.circular(22), borderSide: BorderSide.none),
                ),
              ),
            ),
            const SizedBox(width: 4),
            IconButton.filled(
              tooltip: tr('Send', 'Kirim'),
              onPressed: enabled && input.text.trim().isNotEmpty ? _sendText : null,
              icon: const Icon(Icons.send),
            ),
          ]),
        ),
      );

  Widget _bubble(Map m) {
    final out = m['dir'] == 'out';
    final isFile = m['type'] == 'file';
    final status = '${m['status']}';
    final failed = status == 'failed';
    final color = out ? const Color(0xFF2563EB) : panel;
    Widget body;
    if (isFile) {
      body = _fileBody(m, out);
    } else {
      body = Text('${m['text']}', style: const TextStyle(fontSize: 15, height: 1.35));
    }
    String meta = fmtTime(m['ts'] as int);
    if (out) {
      if (status == 'sent') meta += '  ✓';
      if (status == 'sending' && !isFile) meta += '  …';
    }
    return Align(
      alignment: out ? Alignment.centerRight : Alignment.centerLeft,
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: MediaQuery.of(context).size.width * .78),
        child: GestureDetector(
          onLongPress: () => _menu(m),
          onTap: isFile && !out && status == 'received' ? () => widget.openFile('${m['id']}') : null,
          child: Container(
            padding: const EdgeInsets.fromLTRB(12, 9, 12, 7),
            decoration: BoxDecoration(
              color: color,
              borderRadius: BorderRadius.only(
                topLeft: const Radius.circular(16),
                topRight: const Radius.circular(16),
                bottomLeft: Radius.circular(out ? 16 : 4),
                bottomRight: Radius.circular(out ? 4 : 16),
              ),
              border: failed ? Border.all(color: Colors.red.shade300) : null,
            ),
            child: Column(crossAxisAlignment: CrossAxisAlignment.end, mainAxisSize: MainAxisSize.min, children: [
              Align(alignment: Alignment.centerLeft, widthFactor: 1, child: body),
              if (failed)
                Padding(
                  padding: const EdgeInsets.only(top: 4),
                  child: Text('⚠ ${m['error'] ?? tr('failed', 'gagal')}', style: TextStyle(color: Colors.red.shade200, fontSize: 12)),
                ),
              const SizedBox(height: 3),
              Text(meta, style: TextStyle(fontSize: 11, color: out ? Colors.white70 : muted)),
            ]),
          ),
        ),
      ),
    );
  }

  Widget _fileBody(Map m, bool out) {
    final mime = '${m['mime'] ?? ''}';
    final status = '${m['status']}';
    final p = store.progress[m['id']];
    final path = m['path'] as String?;
    final isImage = mime.startsWith('image/');
    Widget? thumb;
    if (!out && status == 'received' && isImage && path != null && File(path).existsSync()) {
      thumb = ClipRRect(
        borderRadius: BorderRadius.circular(10),
        child: Image.file(File(path), width: 220, height: 220, fit: BoxFit.cover, cacheWidth: 440,
            errorBuilder: (_, _, _) => const SizedBox()),
      );
    }
    final icon = isFolder(m) ? Icons.folder : fileIcon(mime);
    String sub = fileInfo(m);
    Widget? bar;
    if (status == 'sending' || status == 'receiving') {
      final done = (p?['done'] as num?) ?? 0;
      final total = (p?['total'] as num?) ?? ((m['size'] as num?) ?? 1);
      final speed = (p?['speed'] as num?) ?? 0;
      final pct = total == 0 ? 0 : done * 100 / total;
      final retry = m['retry'] != null ? ' · ${tr('retry', 'coba lagi')} #${m['retry']}' : '';
      sub = '${m['unpacking'] == true ? '${tr('unpacking', 'membongkar')} ' : ''}${pct.toStringAsFixed(0)}% · ${fmtSize(speed)}/s$retry';
      bar = Padding(
        padding: const EdgeInsets.only(top: 6),
        child: LinearProgressIndicator(value: total == 0 ? null : done / total, minHeight: 3, color: out ? Colors.white : accent,
            backgroundColor: out ? Colors.white24 : line),
      );
    } else if (status == 'waiting') {
      sub += ' · ${tr('waiting…', 'menunggu…')}';
    } else if (status == 'cancelled') {
      sub += ' · ${cancelledText(m)}';
    } else if (status == 'received' && m['dest'] != null) {
      sub += ' · ${tr('moving…', 'memindahkan…')}';
    } else if (m['note'] == 'zip') {
      sub += ' · ${tr('kept as ZIP: could not unpack', 'disimpan sebagai ZIP: tidak bisa dibongkar')}';
    }
    return Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisSize: MainAxisSize.min, children: [
      if (thumb != null) ...[thumb, const SizedBox(height: 6)],
      Row(mainAxisSize: MainAxisSize.min, children: [
        if (thumb == null) ...[
          Container(
            width: 42,
            height: 42,
            decoration: BoxDecoration(color: out ? Colors.white24 : line, borderRadius: BorderRadius.circular(10)),
            child: Icon(icon, color: Colors.white),
          ),
          const SizedBox(width: 10),
        ],
        Flexible(
          child: Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisSize: MainAxisSize.min, children: [
            Text('${m['name']}', maxLines: 2, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 14, fontWeight: FontWeight.w600)),
            Text(sub, style: TextStyle(fontSize: 12, color: out ? Colors.white70 : muted)),
          ]),
        ),
        if (active(m))
          IconButton(
            tooltip: tr('Cancel', 'Batal'),
            visualDensity: VisualDensity.compact,
            onPressed: () => core.invokeMethod('cancel', {'id': m['id']}),
            icon: Icon(Icons.close, size: 20, color: out ? Colors.white : muted),
          ),
      ]),
      if (bar != null) SizedBox(width: 200, child: bar),
    ]);
  }
}
