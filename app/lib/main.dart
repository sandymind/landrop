import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';

const core = MethodChannel('landrop/core');
const events = EventChannel('landrop/events');

final bool isId = Platform.localeName.startsWith('id') || Platform.localeName.startsWith('in');
String tr(String en, String id) => isId ? id : en;

/// 'tv' atau 'phone' (dari sisi Kotlin), untuk teks yang berbeda.
String deviceKind = 'tv';

const bg = Color(0xFF15181D);
const panel = Color(0xFF1D2128);
const line = Color(0xFF2B313B);
const muted = Color(0xFF9AA1AB);
const accent = Color(0xFF3B82F6);

void main() => runApp(const App());

class App extends StatelessWidget {
  const App({super.key});

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'LanDrop',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        brightness: Brightness.dark,
        scaffoldBackgroundColor: bg,
        colorScheme: ColorScheme.fromSeed(seedColor: accent, brightness: Brightness.dark, surface: panel),
        focusColor: accent.withValues(alpha: .35),
        useMaterial3: true,
      ),
      home: const Home(),
    );
  }
}

String fmtSize(num b) {
  if (b < 1024) return '$b B';
  if (b < 1048576) return '${(b / 1024).toStringAsFixed(0)} KB';
  if (b < 1073741824) return '${(b / 1048576).toStringAsFixed(1)} MB';
  return '${(b / 1073741824).toStringAsFixed(2)} GB';
}

String fmtTime(int ts) {
  final d = DateTime.fromMillisecondsSinceEpoch(ts);
  final n = DateTime.now();
  final hm = '${d.hour.toString().padLeft(2, '0')}:${d.minute.toString().padLeft(2, '0')}';
  if (d.year == n.year && d.month == n.month && d.day == n.day) return hm;
  return '${d.day}/${d.month} $hm';
}

/// Status dari sisi Kotlin (server LanDrop).
class Store extends ChangeNotifier {
  Map<String, dynamic> s = {};
  final progress = <String, Map<String, dynamic>>{};
  final moving = <String, Map<String, dynamic>>{};
  final _incoming = StreamController<Map<String, dynamic>>.broadcast();
  Stream<Map<String, dynamic>> get incoming => _incoming.stream;
  Timer? _t;

  Store() {
    refresh();
    events.receiveBroadcastStream().listen((raw) {
      final e = jsonDecode(raw as String) as Map<String, dynamic>;
      final ev = e['event'] as String;
      final data = (e['data'] as Map).cast<String, dynamic>();
      if (ev == 'progress' || ev == 'moving') {
        (ev == 'progress' ? progress : moving)[data['id'] as String] = data;
        notifyListeners();
        return;
      }
      if (ev == 'msg' && data['dest'] == null) moving.remove(data['id']);
      if (ev == 'received' || ev == 'text' || ev == 'share') _incoming.add({'event': ev, ...data});
      if (ev == 'msg' && data['status'] != 'receiving') progress.remove(data['id']);
      _t?.cancel();
      _t = Timer(const Duration(milliseconds: 150), refresh);
    });
    // IP bisa berubah (DHCP), cek sesekali
    Timer.periodic(const Duration(seconds: 20), (_) => refresh());
  }

  Future<void> refresh() async {
    final r = await core.invokeMethod<String>('state');
    s = jsonDecode(r!) as Map<String, dynamic>;
    deviceKind = s['kind'] as String? ?? 'tv';
    notifyListeners();
  }

  List get history => (s['history'] as List?) ?? [];
  bool get isPhone => s['kind'] == 'phone';
}

class Home extends StatefulWidget {
  const Home({super.key});

  @override
  State<Home> createState() => _HomeState();
}

class _HomeState extends State<Home> {
  final store = Store();
  StreamSubscription? _sub;

  static bool _aboutShown = false;

  @override
  void initState() {
    super.initState();
    _sub = store.incoming.listen(_onIncoming);
    store.addListener(_firstAbout);
  }

  void _firstAbout() {
    if (_aboutShown || store.s.isEmpty) return;
    _aboutShown = true;
    store.removeListener(_firstAbout);
    WidgetsBinding.instance.addPostFrameCallback((_) async {
      if (!mounted) return;
      // dibuka dari Share → LanDrop: langsung pilih tujuan, tanpa popup Tentang
      if (await _handleShare()) return;
      if (mounted) showAbout(context, '${store.s['version']}');
    });
  }

  @override
  void dispose() {
    _sub?.cancel();
    super.dispose();
  }

  bool _dialogOpen = false;

  void _onIncoming(Map<String, dynamic> e) async {
    if (!mounted) return;
    if (e['event'] == 'share') {
      _handleShare();
      return;
    }
    if (e['event'] == 'text') {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        duration: const Duration(seconds: 10),
        content: Text('${e['from']}: ${e['text']}', style: const TextStyle(fontSize: 18)),
      ));
      return;
    }
    final name = e['name'] as String? ?? '';
    final lower = name.toLowerCase();
    final playable = ['.mp4', '.mkv', '.mov', '.3gp', '.webm', '.avi', '.jpg', '.jpeg', '.png', '.webp', '.heic', '.gif', '.m4v']
        .any(lower.endsWith);
    if (!playable || _dialogOpen) {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(tr('Received: $name', 'Diterima: $name'))));
      return;
    }
    _dialogOpen = true;
    final play = await showDialog<bool>(
      context: context,
      builder: (c) => AlertDialog(
        title: Text(tr('New file from ${e['from']}', 'File baru dari ${e['from']}')),
        content: Text(name, style: const TextStyle(fontSize: 18)),
        actions: [
          TextButton(onPressed: () => Navigator.pop(c, false), child: Text(tr('Later', 'Nanti'))),
          FilledButton(autofocus: true, onPressed: () => Navigator.pop(c, true),
              child: Text(store.isPhone ? tr('Open', 'Buka') : tr('Play now', 'Putar sekarang'))),
        ],
      ),
    );
    _dialogOpen = false;
    if (play == true) openFile(e['id'] as String);
  }

  Future<void> openFile(String id) async {
    final r = await core.invokeMethod<String>('open', {'id': id});
    if (!mounted) return;
    if (r == 'missing') {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(tr('File not found (flash drive unplugged?)', 'File tidak ditemukan (flashdisk dicabut?)'))));
    } else if (r == 'noapp') {
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(tr('No app can open this file', 'Tidak ada aplikasi untuk membuka file ini'))));
    }
  }

  Future<void> deleteItem(Map m) async {
    final hasFile = m['type'] == 'file';
    final canBlock = m['dir'] != 'out' && '${m['peer'] ?? ''}'.isNotEmpty;
    final r = await showDialog<String>(
      context: context,
      builder: (c) => AlertDialog(
        title: Text(m['name'] ?? m['text'] ?? ''),
        content: Text(hasFile
            ? tr('Delete the file from this device, or only remove it from this list?', 'Hapus file dari perangkat ini, atau hanya dari daftar ini?')
            : tr('Remove this message?', 'Hapus pesan ini?')),
        actions: [
          TextButton(autofocus: true, onPressed: () => Navigator.pop(c), child: Text(tr('Cancel', 'Batal'))),
          if (canBlock)
            TextButton(
                style: TextButton.styleFrom(foregroundColor: Colors.red.shade300),
                onPressed: () => Navigator.pop(c, 'block'),
                child: Text(tr('Block sender', 'Blokir pengirim'))),
          if (hasFile) TextButton(onPressed: () => Navigator.pop(c, 'list'), child: Text(tr('List only', 'Dari daftar saja'))),
          if (!hasFile || m['dir'] != 'out') FilledButton(
              style: FilledButton.styleFrom(backgroundColor: Colors.red.shade700),
              onPressed: () => Navigator.pop(c, 'file'),
              child: Text(hasFile ? tr('Delete file', 'Hapus file') : tr('Remove', 'Hapus'))),
        ],
      ),
    );
    if (r == null) return;
    if (r == 'block') {
      await core.invokeMethod('block', {'id': m['peer']});
      if (mounted) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
            content: Text(tr('${m['from']} is blocked. Unblock in Settings.', '${m['from']} diblokir. Buka blokir di Pengaturan.'))));
      }
      store.refresh();
      return;
    }
    await core.invokeMethod('delete', {'id': m['id'], 'file': r == 'file'});
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      body: ListenableBuilder(
        listenable: store,
        builder: (context, _) {
          final s = store.s;
          if (s.isEmpty) return const Center(child: CircularProgressIndicator());
          if (store.isPhone) return _phone(s);
          return Row(children: [
            SizedBox(width: 360, child: _side(s)),
            Expanded(child: _files(s)),
          ]);
        },
      ),
    );
  }

  Widget _side(Map<String, dynamic> s) {
    final link = s['link'] as String? ?? '';
    final peers = (s['peers'] as List?) ?? [];
    final phones = (s['phones'] as List?) ?? [];
    return Container(
      color: panel,
      padding: const EdgeInsets.fromLTRB(28, 24, 28, 18),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Row(children: [
          Image.asset('assets/icon.png', width: 34, height: 34),
          const SizedBox(width: 10),
          const Text('LanDrop', style: TextStyle(fontSize: 24, fontWeight: FontWeight.bold)),
        ]),
        const SizedBox(height: 4),
        Text('${s['name']}', style: const TextStyle(color: muted, fontSize: 15), overflow: TextOverflow.ellipsis),
        const SizedBox(height: 18),
        if (link.isNotEmpty) ...[
          Center(
            child: Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(color: Colors.white, borderRadius: BorderRadius.circular(12)),
              child: QrImageView(data: link, size: 190, padding: EdgeInsets.zero),
            ),
          ),
          const SizedBox(height: 12),
          Text(tr('Scan with your phone camera to send videos and photos to this TV', 'Scan pakai kamera HP untuk kirim video & foto ke TV ini'),
              textAlign: TextAlign.center, style: const TextStyle(fontSize: 15, height: 1.35)),
          const SizedBox(height: 4),
          Center(child: Text((s['ips'] as List).first, style: const TextStyle(color: muted, fontSize: 13))),
        ] else
          Text(tr('Not connected to a network', 'Tidak terhubung ke jaringan'), style: const TextStyle(color: Colors.orange)),
        const SizedBox(height: 16),
        Text(tr('CONNECTED', 'TERHUBUNG'), style: const TextStyle(color: muted, fontSize: 12, letterSpacing: 1)),
        const SizedBox(height: 6),
        Expanded(
          child: ListView(children: [
            for (final p in peers) _peerRow(Icons.laptop, '${p['name']}'),
            for (final _ in phones) _peerRow(Icons.smartphone, tr('Phone (browser)', 'HP (browser)')),
            if (peers.isEmpty && phones.isEmpty)
              Text(tr('No devices yet', 'Belum ada perangkat'), style: const TextStyle(color: muted, fontSize: 14)),
          ]),
        ),
        Row(children: [
          Expanded(
            child: OutlinedButton.icon(
              onPressed: () async {
                await Navigator.push(context, MaterialPageRoute(builder: (_) => SettingsPage(store: store)));
                store.refresh();
              },
              icon: const Icon(Icons.settings),
              label: Text(tr('Settings', 'Pengaturan')),
            ),
          ),
          const SizedBox(width: 10),
          OutlinedButton(
            onPressed: () => showAbout(context, '${s['version']}'),
            child: Row(mainAxisSize: MainAxisSize.min, children: [
              const Icon(Icons.info_outline, size: 18),
              const SizedBox(width: 6),
              Text(tr('About', 'Tentang')),
            ]),
          ),
        ]),
      ]),
    );
  }

  Widget _peerRow(IconData icon, String name) => Padding(
        padding: const EdgeInsets.symmetric(vertical: 3),
        child: Row(children: [
          Icon(icon, size: 18, color: Colors.greenAccent),
          const SizedBox(width: 8),
          Expanded(child: Text(name, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 15))),
        ]),
      );

  Widget _folderBanner(Map<String, dynamic> s) {
    final st = s['dir_status'];
    final allFiles = s['all_files'] == true || store.isPhone;
    final ok = st == 'ok' && allFiles;
    final dir = s['save_dir'] as String? ?? '';
    final text = !allFiles
        ? tr('LanDrop needs "All files access" to save to the flash drive. Open Settings.',
            'LanDrop perlu izin "Akses semua file" untuk menyimpan ke flashdisk. Buka Pengaturan.')
        : st == 'missing'
            ? tr('Save folder not found (flash drive unplugged?): $dir', 'Folder simpan tidak ada (flashdisk dicabut?): $dir')
            : st == 'readonly'
                ? tr('Save folder is read-only (NTFS flash drive? Use exFAT): $dir', 'Folder simpan tidak bisa ditulis (flashdisk NTFS? Pakai exFAT): $dir')
                : tr('Saved to: $dir', 'Disimpan ke: $dir');
    return Container(
      margin: const EdgeInsets.only(bottom: 12),
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
      decoration: BoxDecoration(
        color: ok ? panel : Colors.orange.withValues(alpha: .15),
        border: Border.all(color: ok ? line : Colors.orange),
        borderRadius: BorderRadius.circular(10),
      ),
      child: Row(children: [
        Icon(ok ? (store.isPhone ? Icons.folder_outlined : Icons.usb) : Icons.warning_amber, color: ok ? muted : Colors.orange, size: 20),
        const SizedBox(width: 10),
        Expanded(child: Text(text, style: TextStyle(color: ok ? muted : Colors.orange.shade200, fontSize: 14))),
      ]),
    );
  }

  Widget _files(Map<String, dynamic> s) {
    final items = store.history;
    return Padding(
      padding: const EdgeInsets.fromLTRB(28, 24, 28, 12),
      child: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Text(tr('Received', 'Diterima'), style: const TextStyle(fontSize: 24, fontWeight: FontWeight.bold)),
        const SizedBox(height: 12),
        _folderBanner(s),
        Expanded(
          child: items.isEmpty
              ? Center(
                  child: Text(
                    tr('Nothing yet.\nScan the QR code with a phone, or send from LanDrop on a laptop.',
                        'Belum ada file.\nScan QR code pakai HP, atau kirim dari LanDrop di laptop.'),
                    textAlign: TextAlign.center,
                    style: const TextStyle(color: muted, fontSize: 18, height: 1.5),
                  ),
                )
              : ListView.builder(
                  itemCount: items.length,
                  itemBuilder: (c, i) => _item(items[i] as Map, i == 0),
                ),
        ),
      ]),
    );
  }

  Widget _item(Map m, bool first) {
    final isFile = m['type'] == 'file';
    final mime = (m['mime'] as String?) ?? '';
    final status = m['status'];
    final p = store.progress[m['id']];
    final icon = !isFile
        ? Icons.chat_bubble_outline
        : mime.startsWith('video/')
            ? Icons.movie_outlined
            : mime.startsWith('image/')
                ? Icons.image_outlined
                : Icons.insert_drive_file_outlined;
    final out = m['dir'] == 'out';
    String sub = '${out ? '→ ' : ''}${m['from']} · ${fmtTime(m['ts'] as int)}';
    if (isFile) sub += ' · ${fmtSize(m['size'] as num)}';
    Widget? trailing;
    if (status == 'receiving' || status == 'sending') {
      final done = (p?['done'] as num?) ?? 0;
      final total = (p?['total'] as num?) ?? (m['size'] as num? ?? 1);
      final speed = (p?['speed'] as num?) ?? 0;
      final retry = m['retry'] != null ? ' · ${tr('retry', 'coba lagi')} #${m['retry']}' : '';
      sub += ' · ${status == 'sending' ? tr('sending', 'mengirim') : tr('receiving', 'menerima')}$retry ${(done * 100 / (total == 0 ? 1 : total)).toStringAsFixed(0)}% · ${fmtSize(speed)}/s';
      trailing = SizedBox(width: 120, child: LinearProgressIndicator(value: total == 0 ? null : done / total));
    } else if (status == 'received' && m['dest'] != null) {
      final mv = store.moving[m['id']];
      final err = m['move_error'];
      if (err != null) {
        sub += ' · $err';
      } else if (mv == null) {
        sub += ' · ${tr('waiting to move to flash drive', 'menunggu dipindah ke flashdisk')}';
      } else {
        final done = mv['done'] as num, total = (mv['total'] as num) == 0 ? 1 : mv['total'] as num;
        sub += ' · ${tr('moving to flash drive', 'memindahkan ke flashdisk')} ${(done * 100 / total).toStringAsFixed(0)}%';
        trailing = SizedBox(width: 120, child: LinearProgressIndicator(value: done / total, color: Colors.teal));
      }
    } else if (status == 'failed') {
      sub += ' · ${tr('failed', 'gagal')}: ${m['error'] ?? ''}';
    } else if (status == 'sent') {
      sub += ' · ✓ ${tr('sent', 'terkirim')}';
    }
    return Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: Row(children: [
        Expanded(
          child: Material(
            color: panel,
            borderRadius: BorderRadius.circular(10),
            child: ListTile(
              autofocus: first && !store.isPhone,
              dense: store.isPhone,
              shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
              leading: Icon(icon, size: 30, color: status == 'failed' ? Colors.red.shade300 : null),
              title: Text(isFile ? '${m['name']}' : '${m['text']}', maxLines: 2, overflow: TextOverflow.ellipsis,
                  style: TextStyle(fontSize: store.isPhone ? 15 : 18)),
              subtitle: Text(sub, style: TextStyle(color: status == 'failed' ? Colors.red.shade200 : muted, fontSize: store.isPhone ? 12 : 14)),
              trailing: trailing,
              onTap: isFile && status == 'received' && !out ? () => openFile(m['id'] as String) : null,
              onLongPress: !isFile ? () {
                Clipboard.setData(ClipboardData(text: '${m['text']}'));
                ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(tr('Copied', 'Disalin'))));
              } : null,
              enabled: true,
            ),
          ),
        ),
        const SizedBox(width: 6),
        IconButton(
          tooltip: tr('Delete', 'Hapus'),
          onPressed: status == 'receiving' || status == 'sending' ? null : () => deleteItem(m),
          icon: const Icon(Icons.delete_outline),
        ),
      ]),
    );
  }

  // ---------------------------------------------------------------- HP
  IconData _kindIcon(String? k) => k == 'tv' ? Icons.tv : k == 'phone' ? Icons.smartphone : Icons.laptop;

  Widget _phone(Map<String, dynamic> s) {
    final peers = (s['peers'] as List?) ?? [];
    final items = store.history;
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
          IconButton(tooltip: tr('Receive from a phone', 'Terima dari HP lain'), icon: const Icon(Icons.qr_code_2), onPressed: () => _showLink(s)),
          IconButton(
            tooltip: tr('Settings', 'Pengaturan'),
            icon: const Icon(Icons.settings_outlined),
            onPressed: () async {
              await Navigator.push(context, MaterialPageRoute(builder: (_) => SettingsPage(store: store)));
              store.refresh();
            },
          ),
          IconButton(tooltip: tr('About', 'Tentang'), icon: const Icon(Icons.info_outline), onPressed: () => showAbout(context, '${s['version']}')),
        ],
      ),
      body: Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 6),
          child: Text(tr('SEND TO', 'KIRIM KE'), style: const TextStyle(color: muted, fontSize: 12, letterSpacing: 1)),
        ),
        if (peers.isEmpty)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 16, 8),
            child: Row(children: [
              const SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2)),
              const SizedBox(width: 12),
              Expanded(
                child: Text(tr('Looking for devices… Open LanDrop on the laptop or TV, on the same Wi-Fi.',
                    'Mencari perangkat… Buka LanDrop di laptop atau TV, di Wi-Fi yang sama.'),
                    style: const TextStyle(color: muted, fontSize: 13)),
              ),
            ]),
          ),
        for (final p in peers)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 0, 12, 6),
            child: Material(
              color: panel,
              borderRadius: BorderRadius.circular(12),
              child: ListTile(
                shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12)),
                leading: Icon(_kindIcon(p['kind'] as String?), color: Colors.greenAccent),
                title: Text('${p['name']}', overflow: TextOverflow.ellipsis),
                subtitle: Text('${p['host']}', style: const TextStyle(color: muted, fontSize: 12), overflow: TextOverflow.ellipsis),
                onTap: () => _pickAndSend(p as Map),
                trailing: Row(mainAxisSize: MainAxisSize.min, children: [
                  IconButton(tooltip: tr('Send text', 'Kirim teks'), icon: const Icon(Icons.chat_bubble_outline), onPressed: () => _sendText(p as Map)),
                  FilledButton.icon(
                    style: FilledButton.styleFrom(padding: const EdgeInsets.symmetric(horizontal: 12)),
                    onPressed: () => _pickAndSend(p as Map),
                    icon: const Icon(Icons.upload, size: 18),
                    label: Text(tr('Files', 'File')),
                  ),
                ]),
              ),
            ),
          ),
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 10, 16, 6),
          child: Text(tr('HISTORY', 'RIWAYAT'), style: const TextStyle(color: muted, fontSize: 12, letterSpacing: 1)),
        ),
        Expanded(
          child: items.isEmpty
              ? Center(
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Text(
                      tr('Tap a device to send photos, videos or files.\nTip: in the Gallery, choose Share → LanDrop.',
                          'Ketuk perangkat untuk kirim foto, video atau file.\nTips: di Galeri, pilih Bagikan → LanDrop.'),
                      textAlign: TextAlign.center,
                      style: const TextStyle(color: muted, fontSize: 14, height: 1.5),
                    ),
                  ),
                )
              : ListView.builder(
                  padding: const EdgeInsets.fromLTRB(12, 0, 4, 12),
                  itemCount: items.length,
                  itemBuilder: (c, i) => _item(items[i] as Map, false),
                ),
        ),
      ]),
    );
  }

  void _showLink(Map<String, dynamic> s) {
    final link = s['link'] as String? ?? '';
    showDialog(
      context: context,
      builder: (c) => AlertDialog(
        backgroundColor: panel,
        title: Text(tr('Receive from another phone', 'Terima dari HP lain')),
        content: Column(mainAxisSize: MainAxisSize.min, children: [
          if (link.isEmpty)
            Text(tr('Not connected to Wi-Fi', 'Belum terhubung ke Wi-Fi'))
          else ...[
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(color: Colors.white, borderRadius: BorderRadius.circular(12)),
              child: QrImageView(data: link, size: 220, padding: EdgeInsets.zero),
            ),
            const SizedBox(height: 12),
            Text(tr('Scan with the other phone\'s camera. It can send without installing anything (keep LanDrop open here).',
                'Scan pakai kamera HP lain. HP itu bisa kirim tanpa install apa pun (biarkan LanDrop terbuka di sini).'),
                textAlign: TextAlign.center, style: const TextStyle(color: muted, fontSize: 13)),
          ],
        ]),
        actions: [TextButton(onPressed: () => Navigator.pop(c), child: Text(tr('Close', 'Tutup')))],
      ),
    );
  }

  Future<void> _pickAndSend(Map peer) async {
    final r = await core.invokeMethod<String>('pick');
    if (r == null) return;
    final files = jsonDecode(r) as List;
    await core.invokeMethod('send', {'peer': peer['id'], 'uris': [for (final f in files) f['uri']]});
    _sentToast(peer, files.length);
  }

  void _sentToast(Map peer, int n) {
    if (!mounted) return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        content: Text(tr('Sending $n file(s) to ${peer['name']}…', 'Mengirim $n file ke ${peer['name']}…'))));
  }

  Future<void> _sendText(Map peer, [String initial = '']) async {
    final c = TextEditingController(text: initial);
    final text = await showDialog<String>(
      context: context,
      builder: (d) => AlertDialog(
        backgroundColor: panel,
        title: Text(tr('Text to ${peer['name']}', 'Teks ke ${peer['name']}')),
        content: TextField(controller: c, autofocus: true, minLines: 1, maxLines: 6,
            decoration: InputDecoration(hintText: tr('Message or link', 'Pesan atau link'))),
        actions: [
          TextButton(onPressed: () => Navigator.pop(d), child: Text(tr('Cancel', 'Batal'))),
          FilledButton(onPressed: () => Navigator.pop(d, c.text), child: Text(tr('Send', 'Kirim'))),
        ],
      ),
    );
    if (text == null || text.trim().isEmpty) return;
    await core.invokeMethod('sendText', {'peer': peer['id'], 'text': text});
  }

  bool _shareOpen = false;

  /// Dibuka dari Bagikan → LanDrop: pilih perangkat tujuan lalu kirim.
  Future<bool> _handleShare() async {
    if (_shareOpen) return true;
    final r = await core.invokeMethod<String>('shared');
    if (r == null || !mounted) return false;
    final items = jsonDecode(r) as List;
    if (items.isEmpty) return false;
    final isText = items.first['text'] != null;
    final total = isText ? 0 : items.fold<num>(0, (a, f) => a + ((f['size'] as num?) ?? 0));
    _shareOpen = true;
    final peer = await showModalBottomSheet<Map>(
      context: context,
      backgroundColor: panel,
      showDragHandle: true,
      builder: (c) => ListenableBuilder(
        listenable: store,
        builder: (c, _) {
          final peers = (store.s['peers'] as List?) ?? [];
          return SafeArea(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
                Text(
                    isText
                        ? tr('Send text to…', 'Kirim teks ke…')
                        : tr('Send ${items.length} file(s) (${fmtSize(total)}) to…', 'Kirim ${items.length} file (${fmtSize(total)}) ke…'),
                    style: const TextStyle(fontSize: 17, fontWeight: FontWeight.bold)),
                if (!isText)
                  Padding(
                    padding: const EdgeInsets.only(top: 4),
                    child: Text(items.map((f) => f['name']).take(3).join(', ') + (items.length > 3 ? ', …' : ''),
                        style: const TextStyle(color: muted, fontSize: 12), maxLines: 2, overflow: TextOverflow.ellipsis),
                  ),
                const SizedBox(height: 10),
                if (peers.isEmpty)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 16),
                    child: Row(children: [
                      const SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2)),
                      const SizedBox(width: 12),
                      Expanded(child: Text(tr('Looking for devices on this Wi-Fi…', 'Mencari perangkat di Wi-Fi ini…'), style: const TextStyle(color: muted))),
                    ]),
                  ),
                for (final p in peers)
                  ListTile(
                    contentPadding: EdgeInsets.zero,
                    leading: Icon(_kindIcon(p['kind'] as String?), color: Colors.greenAccent),
                    title: Text('${p['name']}'),
                    subtitle: Text('${p['host']}', style: const TextStyle(color: muted, fontSize: 12)),
                    trailing: const Icon(Icons.send),
                    onTap: () => Navigator.pop(c, p as Map),
                  ),
              ]),
            ),
          );
        },
      ),
    );
    _shareOpen = false;
    if (peer == null) return true;
    if (isText) {
      await _sendText(peer, items.first['text'] as String);
    } else {
      await core.invokeMethod('send', {'peer': peer['id'], 'uris': [for (final f in items) f['uri']]});
      _sentToast(peer, items.length);
    }
    return true;
  }
}

// ------------------------------------------------------------------ pengaturan
class SettingsPage extends StatefulWidget {
  final Store store;
  const SettingsPage({super.key, required this.store});

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.store,
      builder: (context, _) {
        final s = widget.store.s;
        return Scaffold(
          appBar: AppBar(title: Text(tr('Settings', 'Pengaturan')), backgroundColor: bg),
          body: ListView(padding: const EdgeInsets.symmetric(horizontal: 40, vertical: 12), children: [
            if (s['all_files'] != true && s['kind'] == 'tv') ...[
              _label(tr('Permission', 'Izin')),
              Text(
                  tr('Allow "All files access" so LanDrop can save to the flash drive.',
                      'Izinkan "Akses semua file" agar LanDrop bisa menyimpan ke flashdisk.'),
                  style: const TextStyle(color: Colors.orange)),
              const SizedBox(height: 8),
              Align(
                alignment: Alignment.centerLeft,
                child: FilledButton(
                  autofocus: true,
                  onPressed: () async {
                    final ok = await core.invokeMethod<bool>('requestAllFiles');
                    if (ok != true && context.mounted) {
                      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
                          content: Text(tr('Grant it in Settings › Apps › LanDrop › Permissions.',
                              'Berikan di Settings › Apps › LanDrop › Permissions.'))));
                    }
                  },
                  child: Text(tr('Grant permission', 'Beri izin')),
                ),
              ),
            ],
            if (s['overlay'] != true && s['kind'] == 'tv') ...[
              _label(tr('New-file pop-up', 'Pop-up file masuk')),
              Text(
                  tr('Allow "Display over other apps" so a pop-up appears while watching YouTube or other apps.',
                      'Izinkan "Tampil di atas aplikasi lain" agar pop-up muncul saat menonton YouTube atau aplikasi lain.'),
                  style: const TextStyle(color: Colors.orange)),
              const SizedBox(height: 8),
              Align(
                alignment: Alignment.centerLeft,
                child: FilledButton(
                  onPressed: () async {
                    final ok = await core.invokeMethod<bool>('requestOverlay');
                    if (ok != true && context.mounted) {
                      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
                          content: Text(tr('If no settings screen opened, run on a laptop: adb shell appops set id.sandymind.landrop SYSTEM_ALERT_WINDOW allow',
                              'Kalau layar pengaturan tidak terbuka, jalankan dari laptop: adb shell appops set id.sandymind.landrop SYSTEM_ALERT_WINDOW allow'))));
                    }
                  },
                  child: Text(tr('Allow pop-up', 'Izinkan pop-up')),
                ),
              ),
            ],
            _label(tr('Save folder', 'Folder simpan')),
            Text('${s['save_dir']}', style: const TextStyle(fontSize: 16)),
            const SizedBox(height: 8),
            Align(
              alignment: Alignment.centerLeft,
              child: FilledButton.icon(
                autofocus: s['all_files'] == true,
                icon: const Icon(Icons.folder_open),
                onPressed: () async {
                  final dir = await Navigator.push<String>(context, MaterialPageRoute(builder: (_) => const FolderPicker()));
                  if (dir != null) {
                    final st = await core.invokeMethod<String>('setSaveDir', {'path': dir});
                    widget.store.refresh();
                    if (st != 'ok' && context.mounted) {
                      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
                          content: Text(tr('This folder cannot be written (NTFS flash drive? Format it as exFAT).',
                              'Folder ini tidak bisa ditulis (flashdisk NTFS? Format ke exFAT).'))));
                    }
                  }
                },
                label: Text(tr('Choose folder', 'Pilih folder')),
              ),
            ),
            _label(deviceKind == 'tv' ? tr('TV name (shown on laptops)', 'Nama TV (tampil di laptop)') : tr('Device name (shown on laptops)', 'Nama perangkat (tampil di laptop)')),
            _valueRow('${s['name']}', () => _edit(tr('Device name', 'Nama perangkat'), '${s['name']}', (v) => core.invokeMethod('setName', {'name': v}))),
            _label(tr('Pairing key (same as on the laptops; empty = none)', 'Pairing key (sama dengan di laptop; kosong = tanpa)')),
            _valueRow('${s['key'] ?? ''}'.isEmpty ? tr('(none)', '(tanpa)') : '${s['key']}',
                () => _edit(tr('Pairing key', 'Pairing key'), '${s['key'] ?? ''}', (v) => core.invokeMethod('setKey', {'key': v}))),
            _label(tr('Phones', 'HP')),
            Align(
              alignment: Alignment.centerLeft,
              child: OutlinedButton(
                onPressed: () => core.invokeMethod('resetLink').then((_) => widget.store.refresh()),
                child: Text(tr('New QR code (disconnect phones)', 'QR code baru (putuskan HP)')),
              ),
            ),
            _label(tr('Blocked devices', 'Perangkat diblokir')),
            if (((s['blocked'] as List?) ?? []).isEmpty)
              Text(
                  tr('None. To block a sender, select something it sent and choose "Block sender".',
                      'Belum ada. Untuk memblokir, pilih kiriman dari perangkat itu lalu "Blokir pengirim".'),
                  style: const TextStyle(color: muted)),
            for (final b in (s['blocked'] as List?) ?? [])
              Padding(
                padding: const EdgeInsets.only(bottom: 6),
                child: Row(children: [
                  const Icon(Icons.block, color: Colors.redAccent, size: 20),
                  const SizedBox(width: 10),
                  Expanded(child: Text('${b['name']}', overflow: TextOverflow.ellipsis)),
                  OutlinedButton(
                    onPressed: () => core.invokeMethod('unblock', {'id': b['id']}).then((_) => widget.store.refresh()),
                    child: Text(tr('Unblock', 'Buka blokir')),
                  ),
                ]),
              ),
            const SizedBox(height: 28),
            Text('LanDrop ${s['version']} · ${s['host']} · © 2026 Sandy Mind', style: const TextStyle(color: muted)),
          ]),
        );
      },
    );
  }

  Widget _valueRow(String value, VoidCallback onEdit) => Row(children: [
        Expanded(child: Text(value, style: const TextStyle(fontSize: 18), overflow: TextOverflow.ellipsis)),
        const SizedBox(width: 12),
        FilledButton.tonal(onPressed: onEdit, child: Text(tr('Change', 'Ubah'))),
      ]);

  /// Ubah teks lewat dialog: di TV keyboard layar hanya muncul di dialog, remote tidak terjebak di kolom.
  Future<void> _edit(String title, String initial, Future Function(String) save) async {
    final c = TextEditingController(text: initial);
    final v = await showDialog<String>(
      context: context,
      builder: (d) => AlertDialog(
        title: Text(title),
        content: SizedBox(
          width: 420,
          child: TextField(controller: c, autofocus: true, style: const TextStyle(fontSize: 18), onSubmitted: (t) => Navigator.pop(d, t)),
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(d), child: Text(tr('Cancel', 'Batal'))),
          FilledButton(onPressed: () => Navigator.pop(d, c.text), child: Text(tr('Save', 'Simpan'))),
        ],
      ),
    );
    if (v == null) return;
    await save(v.trim());
    widget.store.refresh();
  }

  Widget _label(String t) => Padding(
        padding: const EdgeInsets.only(top: 22, bottom: 6),
        child: Text(t.toUpperCase(), style: const TextStyle(color: muted, fontSize: 13, letterSpacing: 1)),
      );
}

/// Pilih folder: daftar penyimpanan (memori TV, flashdisk) lalu telusuri subfolder.
class FolderPicker extends StatefulWidget {
  const FolderPicker({super.key});

  @override
  State<FolderPicker> createState() => _FolderPickerState();
}

class _FolderPickerState extends State<FolderPicker> {
  String? path;
  String? root;
  List items = [];

  @override
  void initState() {
    super.initState();
    _load(null);
  }

  Future<void> _load(String? p) async {
    final r = p == null
        ? await core.invokeMethod<String>('volumes')
        : await core.invokeMethod<String>('dirs', {'path': p});
    setState(() {
      path = p;
      if (p == null) root = null;
      items = jsonDecode(r!) as List;
    });
  }

  String _parent(String p) => p.substring(0, p.lastIndexOf('/'));

  @override
  Widget build(BuildContext context) {
    return PopScope(
      canPop: path == null,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && path != null) _load(path == root ? null : _parent(path!));
      },
      child: Scaffold(
        appBar: AppBar(backgroundColor: bg, title: Text(path ?? tr('Choose storage', 'Pilih penyimpanan'))),
        body: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 40, vertical: 8),
          child: Column(children: [
            if (path != null)
              Row(children: [
                FilledButton.icon(
                  autofocus: true,
                  icon: const Icon(Icons.check),
                  onPressed: () => Navigator.pop(context, path),
                  label: Text(tr('Save here', 'Simpan di sini')),
                ),
                const SizedBox(width: 12),
                OutlinedButton.icon(
                  icon: const Icon(Icons.create_new_folder_outlined),
                  onPressed: () async {
                    await core.invokeMethod('mkdir', {'path': path, 'name': 'LanDrop'});
                    _load('$path/LanDrop');
                  },
                  label: Text(tr('New "LanDrop" folder', 'Folder baru "LanDrop"')),
                ),
              ]),
            const SizedBox(height: 10),
            Expanded(
              child: ListView(children: [
                for (final (i, it) in items.indexed)
                  ListTile(
                    autofocus: path == null && i == 0,
                    leading: Icon(path == null ? (it['removable'] == true ? Icons.usb : Icons.tv) : Icons.folder, size: 28),
                    title: Text(path == null ? '${it['label']}' : '${it['name']}', style: const TextStyle(fontSize: 18)),
                    subtitle: path == null
                        ? Text(
                            '${tr('free', 'sisa')} ${fmtSize(it['free'] as num)} / ${fmtSize(it['total'] as num)}'
                            '${it['writable'] == true ? '' : ' · ${tr('read-only', 'hanya baca')}'}',
                            style: TextStyle(color: it['writable'] == true ? muted : Colors.orange))
                        : null,
                    onTap: () {
                      if (path == null) root = it['path'] as String;
                      _load(it['path'] as String);
                    },
                  ),
                if (path != null && items.isEmpty)
                  Padding(padding: const EdgeInsets.all(20), child: Text(tr('No subfolders', 'Tidak ada subfolder'), style: const TextStyle(color: muted))),
              ]),
            ),
          ]),
        ),
      ),
    );
  }
}


// ------------------------------------------------------------------ tentang (Sandy Mind)
void showAbout(BuildContext context, String version) {
  showDialog(context: context, builder: (c) => AboutBox(version: version));
}

class AboutBox extends StatelessWidget {
  final String version;
  const AboutBox({super.key, required this.version});

  /// TV tidak bisa membuka website/pembayaran: tampilkan QR untuk discan pakai HP.
  void _scan(BuildContext context, String title, {String? link, String? image}) {
    showDialog(
      context: context,
      builder: (c) => AlertDialog(
        backgroundColor: panel,
        title: Text(title, textAlign: TextAlign.center),
        content: SizedBox(width: 380, child: Column(mainAxisSize: MainAxisSize.min, children: [
          if (image != null)
            ClipRRect(borderRadius: BorderRadius.circular(10), child: Image.asset(image, height: 300))
          else
            Container(
              padding: const EdgeInsets.all(12),
              decoration: BoxDecoration(color: Colors.white, borderRadius: BorderRadius.circular(12)),
              child: QrImageView(data: link!, size: 220, padding: EdgeInsets.zero),
            ),
          const SizedBox(height: 12),
          Text(
            image != null
                ? tr('Scan with any e-wallet or banking app (GoPay, OVO, DANA, ShopeePay, m-banking). Thank you!',
                    'Scan pakai e-wallet atau m-banking apa saja (GoPay, OVO, DANA, ShopeePay, dll). Terima kasih!')
                : '${tr('Scan with your phone camera', 'Scan pakai kamera HP')}\n$link',
            textAlign: TextAlign.center,
            style: const TextStyle(color: muted, fontSize: 14, height: 1.4),
          ),
        ])),
        actionsAlignment: MainAxisAlignment.center,
        actions: [FilledButton.tonal(autofocus: true, onPressed: () => Navigator.pop(c), child: Text(tr('Close', 'Tutup')))],
      ),
    );
  }

  Widget _btn(BuildContext context, {required Widget child, required VoidCallback onTap, Color? bgColor, Color? fg}) {
    return SizedBox(
      width: double.infinity,
      height: 40,
      child: FilledButton(
        style: FilledButton.styleFrom(
          backgroundColor: bgColor ?? bg,
          foregroundColor: fg ?? Colors.white,
          side: bgColor == null ? const BorderSide(color: line) : null,
          shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
        ),
        onPressed: onTap,
        child: child,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    return Dialog(
      backgroundColor: panel,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16)),
      insetPadding: const EdgeInsets.symmetric(vertical: 12),
      child: SizedBox(
        width: 440,
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(32, 20, 32, 14),
          child: Column(mainAxisSize: MainAxisSize.min, children: [
            Image.asset('assets/sandymind-logo-white.png', width: 150),
            const SizedBox(height: 10),
            Row(mainAxisAlignment: MainAxisAlignment.center, children: [
              Image.asset('assets/icon.png', width: 26, height: 26),
              const SizedBox(width: 10),
              const Text('LanDrop', style: TextStyle(fontSize: 20, fontWeight: FontWeight.bold)),
            ]),
            const SizedBox(height: 4),
            Text(deviceKind == 'tv' ? tr('Version $version for Android TV', 'Versi $version untuk Android TV') : tr('Version $version for Android', 'Versi $version untuk Android'),
                style: const TextStyle(color: muted, fontSize: 14)),
            const SizedBox(height: 8),
            Text(
              deviceKind == 'tv'
                  ? tr('Send videos, photos and files from phones and laptops to this TV over the same Wi-Fi. No flash drive swapping, no cables, no internet.',
                      'Kirim video, foto dan file dari HP dan laptop ke TV ini lewat Wi-Fi yang sama. Tanpa bongkar-pasang flashdisk, tanpa kabel, tanpa internet.')
                  : tr('Send photos, videos and files from this phone to laptops and TVs over the same Wi-Fi. No cables, no internet, encrypted.',
                      'Kirim foto, video dan file dari HP ini ke laptop dan TV lewat Wi-Fi yang sama. Tanpa kabel, tanpa internet, terenkripsi.'),
              textAlign: TextAlign.center,
              style: const TextStyle(fontSize: 14, height: 1.4),
            ),
            const SizedBox(height: 12),
            _btn(context,
                onTap: () => _scan(context, 'Sandy Mind Website', link: 'https://sandymind.my.id'),
                child: Row(mainAxisAlignment: MainAxisAlignment.center, children: [
                  const Text('🌐  Sandy Mind Website  ', style: TextStyle(fontWeight: FontWeight.w600)),
                  const Text('sandymind.my.id', style: TextStyle(color: muted)),
                ])),
            const SizedBox(height: 8),
            _btn(context,
                bgColor: const Color(0xFFFAAE2B),
                fg: const Color(0xFF1D2330),
                onTap: () => _scan(context, tr('Support via Saweria', 'Dukung via Saweria'), link: 'https://saweria.co/sandymind'),
                child: Text('☕  ${tr('Support via Saweria', 'Dukung via Saweria')}', style: const TextStyle(fontWeight: FontWeight.w600))),
            const SizedBox(height: 8),
            _btn(context,
                bgColor: const Color(0xFFE8232F),
                onTap: () => _scan(context, tr('Support via QRIS', 'Dukung via QRIS'), image: 'assets/qris.jpg'),
                child: Text('📱  ${tr('Support via QRIS', 'Dukung via QRIS')}', style: const TextStyle(fontWeight: FontWeight.w600))),
            const SizedBox(height: 10),
            Text('© 2026 Sandy Mind · ${tr('Made in Palu', 'Dibuat di Palu')}', style: const TextStyle(color: muted, fontSize: 13)),
            const SizedBox(height: 8),
            FilledButton.tonal(autofocus: true, onPressed: () => Navigator.pop(context), child: Text(tr('Close', 'Tutup'))),
          ]),
        ),
      ),
    );
  }
}
