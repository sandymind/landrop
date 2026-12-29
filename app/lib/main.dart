import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:qr_flutter/qr_flutter.dart';

import 'folder_page.dart';
import 'phone_chat.dart';
import 'send_picker.dart';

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

/// Transfer file yang masih berjalan atau menunggu giliran (bisa dibatalkan).
bool active(Map m) => m['type'] == 'file' && const ['waiting', 'sending', 'receiving'].contains(m['status']);

String cancelledText(Map m) => m['by_peer'] == true ? tr('cancelled by the other device', 'dibatalkan oleh perangkat lain') : tr('cancelled', 'dibatalkan');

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
        // remote TV: tombol terisi yang sedang terfokus harus jelas terlihat
        filledButtonTheme: FilledButtonThemeData(
          style: ButtonStyle(
            side: WidgetStateProperty.resolveWith((st) =>
                st.contains(WidgetState.focused) && FocusManager.instance.highlightMode == FocusHighlightMode.traditional
                    ? const BorderSide(color: Colors.white, width: 3)
                    : null),
          ),
        ),
        useMaterial3: true,
      ),
      home: const Home(),
    );
  }
}

String fmtSize(num b) {
  if (b < 0) return tr('unknown size', 'ukuran tidak diketahui');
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

// ---------------------------------------------------------------- update otomatis (GitHub Releases)
final updateProgress = StreamController<Map<String, dynamic>>.broadcast();
bool _updateOpen = false;

String _mb(num b) => '${(b / 1048576).toStringAsFixed(1)} MB';

/// Cek versi baru. manual = dari tombol (tampilkan juga "sudah terbaru" / gagal).
Future<void> checkUpdate(BuildContext context, {bool manual = false}) async {
  if (_updateOpen) return;
  Map<String, dynamic> r;
  try {
    r = jsonDecode((await core.invokeMethod<String>('checkUpdate', {'manual': manual}))!) as Map<String, dynamic>;
  } catch (_) {
    return;
  }
  if (!context.mounted) return;
  if (r['prompt'] == true) {
    await _offerUpdate(context, r);
  } else if (manual) {
    final msg = r['error'] != null
        ? tr('Could not check for updates. Check the internet connection.', 'Gagal mengecek pembaruan. Periksa koneksi internet.')
        : tr('LanDrop ${r['current']} is the latest version.', 'LanDrop ${r['current']} sudah versi terbaru.');
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(msg), persist: false));
  }
}

Future<void> _offerUpdate(BuildContext context, Map<String, dynamic> r) async {
  _updateOpen = true;
  final notes = '${r['notes'] ?? ''}'
      .replaceAll(RegExp(r'^#+\s*', multiLine: true), '')
      .replaceAll('**', '')
      .trim();
  final go = await showDialog<bool>(
    context: context,
    builder: (c) => AlertDialog(
      icon: const Icon(Icons.system_update_rounded, size: 36),
      title: Text(tr('LanDrop ${r['latest']} is available', 'LanDrop ${r['latest']} tersedia')),
      content: SizedBox(
        width: 460,
        child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
          Text(tr('You have ${r['current']}. Download: ${_mb(r['size'] ?? 0)}.', 'Versi kamu ${r['current']}. Unduhan: ${_mb(r['size'] ?? 0)}.'),
              style: const TextStyle(color: muted)),
          if (notes.isNotEmpty) ...[
            const SizedBox(height: 10),
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 260),
              child: SingleChildScrollView(child: Text(notes, style: const TextStyle(fontSize: 14, height: 1.4))),
            ),
          ],
        ]),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.pop(c, false), child: Text(tr('Later', 'Nanti'))),
        FilledButton(autofocus: true, onPressed: () => Navigator.pop(c, true), child: Text(tr('Update', 'Perbarui'))),
      ],
    ),
  );
  if (go != true || !context.mounted) {
    _updateOpen = false;
    return;
  }
  await core.invokeMethod('downloadUpdate');
  if (!context.mounted) {
    _updateOpen = false;
    return;
  }
  await showDialog(
    context: context,
    barrierDismissible: false,
    builder: (c) => StreamBuilder<Map<String, dynamic>>(
      stream: updateProgress.stream,
      builder: (c, snap) {
        final d = snap.data ?? const {};
        final total = (d['total'] ?? r['size'] ?? 0) as num;
        final done = (d['done'] ?? 0) as num;
        final String msg;
        var finished = false;
        if (d['error'] != null) {
          finished = true;
          msg = d['error'] == 'perm'
              ? tr('This device does not allow installing apps from LanDrop. Download the APK from GitHub instead.',
                  'Perangkat ini tidak mengizinkan LanDrop memasang aplikasi. Unduh APK dari GitHub saja.')
              : tr('Download failed: ${d['error']}', 'Gagal mengunduh: ${d['error']}');
        } else if (d['perm'] == true) {
          finished = true;
          msg = tr('Allow LanDrop to install apps (the settings screen that just opened), then come back: the installer opens by itself.',
              'Izinkan LanDrop memasang aplikasi (di layar pengaturan yang terbuka), lalu kembali: pemasang terbuka sendiri.');
        } else if (d['ready'] == true) {
          finished = true;
          msg = tr('Downloaded. Choose Install / Update on the next screen.', 'Selesai diunduh. Pilih Instal / Perbarui di layar berikutnya.');
        } else {
          msg = tr('Downloading… ${_mb(done)} of ${_mb(total)}', 'Mengunduh… ${_mb(done)} dari ${_mb(total)}');
        }
        return AlertDialog(
          title: Text('LanDrop ${r['latest']}'),
          content: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
            if (!finished) ...[
              LinearProgressIndicator(value: total > 0 ? (done / total).clamp(0, 1).toDouble() : null),
              const SizedBox(height: 12),
            ],
            Text(msg, style: const TextStyle(height: 1.4)),
          ]),
          actions: [
            if (finished) FilledButton.tonal(autofocus: true, onPressed: () => Navigator.pop(c), child: Text(tr('Close', 'Tutup'))),
          ],
        );
      },
    ),
  );
  _updateOpen = false;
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
      if (ev == 'update_progress') {
        updateProgress.add(data);
        return;
      }
      if (ev == 'update') return;
      if (ev == 'msg' && data['dest'] == null) moving.remove(data['id']);
      if (ev == 'received' || ev == 'text' || ev == 'share' || ev == 'ask' || ev == 'ask_done' || ev == 'update_prompt') _incoming.add({'event': ev, ...data});
      if (ev == 'msg' && !active(data)) progress.remove(data['id']);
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
    // sebagian TV dianggap layar sentuh, sehingga penanda fokus remote tidak digambar
    if (!isPhone) FocusManager.instance.highlightStrategy = FocusHighlightStrategy.alwaysTraditional;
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
    store.addListener(_checkAsking);
    // versi baru? (paling sering sekali sehari per versi, kecuali dibuka dari kartu TV)
    Future.delayed(const Duration(seconds: 3), () {
      if (mounted) checkUpdate(context);
    });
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

  // ---------------------------------------------------------------- tanya dulu (perangkat baru)
  String? _askPid;

  /// Saat aplikasi dibuka: perangkat yang masih menunggu izin langsung ditanyakan.
  void _checkAsking() {
    if (_askPid != null || !mounted) return;
    final a = (store.s['asking'] as List?) ?? [];
    if (a.isEmpty) return;
    final m = (a.first as Map).cast<String, dynamic>();
    WidgetsBinding.instance.addPostFrameCallback((_) => _ask({'peer': m['peer'], 'from': m['from'], 'what': ''}));
  }

  Future<void> _ask(Map<String, dynamic> e) async {
    final pid = '${e['peer']}';
    if (_askPid != null || !mounted) return;
    _askPid = pid;
    final what = '${e['what'] ?? ''}';
    final allow = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (c) => AlertDialog(
        icon: const Icon(Icons.shield_outlined, size: 36),
        title: Text(tr('${e['from']} wants to send', '${e['from']} ingin mengirim')),
        content: Text(
            [
              if (what.isNotEmpty) what,
              tr('This device has never sent anything here. Allow it? Allowed devices are not asked again.',
                  'Perangkat ini belum pernah mengirim ke sini. Izinkan? Perangkat yang sudah diizinkan tidak ditanya lagi.'),
            ].join('\n\n'),
            style: const TextStyle(height: 1.4)),
        actions: [
          TextButton(onPressed: () => Navigator.pop(c, false), child: Text(tr('Decline', 'Tolak'))),
          FilledButton(autofocus: true, onPressed: () => Navigator.pop(c, true), child: Text(tr('Allow', 'Izinkan'))),
        ],
      ),
    );
    if (_askPid != pid) return; // sudah dijawab di tempat lain (kartu TV) / kedaluwarsa
    _askPid = null;
    if (allow != null) await core.invokeMethod('answer', {'id': pid, 'allow': allow});
  }

  void _onIncoming(Map<String, dynamic> e) async {
    if (!mounted) return;
    if (e['event'] == 'update_prompt') {
      checkUpdate(context, manual: true);
      return;
    }
    if (e['event'] == 'ask') {
      _ask(e);
      return;
    }
    if (e['event'] == 'ask_done') {
      if (_askPid == '${e['peer']}') {
        _askPid = null;
        Navigator.of(context).popUntil((r) => r is! DialogRoute);
      }
      return;
    }
    if (e['event'] == 'share') {
      _handleShare();
      return;
    }
    if (store.isPhone && e['peer'] != null && e['peer'] == ChatPage.current) return; // sudah terlihat di chat
    if (store.isPhone) {
      // HP: bilah kecil di bawah + tombol Lihat ke percakapannya (tanpa dialog yang menghalangi)
      final pid = '${e['peer'] ?? ''}';
      final what = e['event'] == 'text' ? '${e['text']}' : '${_isDir(e['id']) ? '📁' : '📎'} ${e['name']}';
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        duration: const Duration(seconds: 6),
        persist: false,
        content: Text('${e['from']}: $what', maxLines: 2, overflow: TextOverflow.ellipsis),
        action: pid.isEmpty ? null : SnackBarAction(label: tr('View', 'Lihat'), onPressed: () => _openChat(pid)),
      ));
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
    if (!playable || _dialogOpen || _isDir(e['id'])) {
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

  bool _isDir(Object? id) => store.history.any((m) => m['id'] == id && isFolder(m as Map));

  Future<void> openFile(String id) async {
    final m = store.history.cast<Map>().where((m) => m['id'] == id).firstOrNull;
    if (m != null && isFolder(m)) {
      if (m['dest'] != null) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(
            content: Text(tr('Still being moved to the flash drive', 'Masih dipindahkan ke flashdisk'))));
        return;
      }
      await Navigator.push(context, MaterialPageRoute(builder: (_) => FolderPage(path: '${m['path']}', title: '${m['name']}')));
      return;
    }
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
        content: Text(hasFile && m['dir'] == 'out'
            ? tr('Remove this from the list? The original is not deleted.', 'Hapus ini dari daftar? Aslinya tidak ikut terhapus.')
            : isFolder(m)
            ? tr('Delete the folder and everything in it from this device, or only remove it from this list?',
                'Hapus folder beserta seluruh isinya dari perangkat ini, atau hanya dari daftar ini?')
            : hasFile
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
              child: Text(isFolder(m) ? tr('Delete folder', 'Hapus folder') : hasFile ? tr('Delete file', 'Hapus file') : tr('Remove', 'Hapus'))),
        ],
      ),
    );
    if (r == null) return;
    if (r == 'block') {
      await core.invokeMethod('block', {'id': m['peer']});
      if (mounted && ChatPage.current == m['peer']) Navigator.of(context).popUntil((r) => r.isFirst);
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
    final kept = tr('New files are kept in the TV\'s storage and moved when it is back.',
        'File baru disimpan dulu di memori TV, lalu dipindah saat flashdisk kembali.');
    final usb = switch (s['usb']) {
      'unreadable' => tr('Flash drive plugged in but not readable. Close other apps that use it (such as MX Player), then unplug it and plug it in again. $kept',
          'Flashdisk tercolok tapi tidak terbaca. Tutup aplikasi lain yang memakainya (mis. MX Player), lalu cabut dan colok lagi. $kept'),
      'other' => tr('This is a different flash drive. To save to it, choose its folder in Settings. $kept',
          'Ini flashdisk yang berbeda. Untuk menyimpan ke sini, pilih foldernya di Pengaturan. $kept'),
      'missing' => tr('Flash drive not plugged in. $kept', 'Flashdisk tidak tercolok. $kept'),
      _ => '',
    };
    final text = !allFiles
        ? tr('LanDrop needs "All files access" to save to the flash drive. Open Settings.',
            'LanDrop perlu izin "Akses semua file" untuk menyimpan ke flashdisk. Buka Pengaturan.')
        : usb.isNotEmpty
            ? usb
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
        Row(children: [
          Expanded(child: Text(tr('Received & sent', 'Diterima & dikirim'), style: const TextStyle(fontSize: 24, fontWeight: FontWeight.bold))),
          FilledButton.icon(
            autofocus: items.isEmpty,
            onPressed: _sendFromTv,
            icon: const Icon(Icons.send),
            label: Text(tr('Send files', 'Kirim file')),
          ),
        ]),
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

  /// Tombol ✕ (atau OK di remote TV) pada transfer yang sedang berjalan/menunggu.
  Future<void> cancelItem(Map m) async {
    final n = store.history.where((x) => active(x as Map)).length;
    final r = await showDialog<String>(
      context: context,
      builder: (c) => AlertDialog(
        title: Text(tr('Cancel this transfer?', 'Batalkan transfer ini?')),
        content: Text('${m['name']}'),
        actions: [
          TextButton(autofocus: true, onPressed: () => Navigator.pop(c), child: Text(tr('Keep going', 'Lanjutkan'))),
          if (n > 1) TextButton(onPressed: () => Navigator.pop(c, 'all'), child: Text(tr('Cancel all ($n)', 'Batalkan semua ($n)'))),
          FilledButton(
              style: FilledButton.styleFrom(backgroundColor: Colors.red.shade700),
              onPressed: () => Navigator.pop(c, 'one'),
              child: Text(tr('Cancel transfer', 'Batalkan transfer'))),
        ],
      ),
    );
    if (r == 'one') await core.invokeMethod('cancel', {'id': m['id']});
    if (r == 'all') await core.invokeMethod('cancelAll', {});
  }

  Widget _item(Map m, bool first) {
    final running = active(m);
    final isFile = m['type'] == 'file';
    final mime = (m['mime'] as String?) ?? '';
    final status = m['status'];
    final p = store.progress[m['id']];
    final icon = !isFile
        ? Icons.chat_bubble_outline
        : isFolder(m)
            ? Icons.folder_outlined
            : fileIcon(mime);
    final out = m['dir'] == 'out';
    String sub = '${out ? '→ ' : ''}${m['from']} · ${fmtTime(m['ts'] as int)}';
    if (isFile) sub += ' · ${fileInfo(m)}';
    Widget? trailing;
    if (status == 'receiving' || status == 'sending') {
      final done = (p?['done'] as num?) ?? 0;
      final total = (p?['total'] as num?) ?? (m['size'] as num? ?? 1);
      final speed = (p?['speed'] as num?) ?? 0;
      final retry = m['retry'] != null ? ' · ${tr('retry', 'coba lagi')} #${m['retry']}' : '';
      sub += ' · ${status == 'sending' ? tr('sending', 'mengirim') : m['unpacking'] == true ? tr('unpacking', 'membongkar') : tr('receiving', 'menerima')}$retry ${(done * 100 / (total == 0 ? 1 : total)).toStringAsFixed(0)}% · ${fmtSize(speed)}/s';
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
    } else if (status == 'waiting') {
      sub += ' · ${tr('waiting…', 'menunggu…')}';
    } else if (status == 'cancelled') {
      sub += ' · ${cancelledText(m)}';
    } else if (status == 'failed') {
      sub += ' · ${tr('failed', 'gagal')}: ${m['error'] ?? ''}';
    } else if (m['note'] == 'zip') {
      sub += ' · ${tr('kept as ZIP: could not unpack', 'disimpan sebagai ZIP: tidak bisa dibongkar')}';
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
              onTap: running ? () => cancelItem(m) : isFile && status == 'received' && !out ? () => openFile(m['id'] as String) : null,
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
          tooltip: running ? tr('Cancel', 'Batal') : tr('Delete', 'Hapus'),
          onPressed: () => running ? cancelItem(m) : deleteItem(m),
          icon: Icon(running ? Icons.close : Icons.delete_outline),
        ),
      ]),
    );
  }

  // ---------------------------------------------------------------- HP
  IconData _kindIcon(String? k) => k == 'tv' ? Icons.tv : k == 'phone' ? Icons.smartphone : Icons.laptop;

  Widget _phone(Map<String, dynamic> s) => ChatList(
        store: store,
        onOpen: (c) => _openChat(c.id),
        onDelete: _deleteChat,
        onQr: () => _showLink(s),
        onSettings: () async {
          await Navigator.push(context, MaterialPageRoute(builder: (_) => SettingsPage(store: store)));
          store.refresh();
        },
        onAbout: () => showAbout(context, '${s['version']}'),
      );

  Future<void> _deleteChat(Chat ch) async {
    final ok = await showDialog<bool>(
      context: context,
      builder: (c) => AlertDialog(
        title: Text(tr('Delete this chat?', 'Hapus percakapan ini?')),
        content: Text(tr('All messages with ${ch.name} are removed from this device. Received files stay in their folder.',
            'Semua pesan dengan ${ch.name} dihapus dari perangkat ini. File yang sudah diterima tetap ada di foldernya.')),
        actions: [
          TextButton(onPressed: () => Navigator.pop(c, false), child: Text(tr('Cancel', 'Batal'))),
          FilledButton(
              style: FilledButton.styleFrom(backgroundColor: Colors.red.shade700),
              onPressed: () => Navigator.pop(c, true),
              child: Text(tr('Delete', 'Hapus'))),
        ],
      ),
    );
    if (ok != true) return;
    await core.invokeMethod('clearChat', {'peer': ch.id});
    store.refresh();
  }

  void _openChat(String id, [String text = '']) {
    if (ChatPage.current == id && text.isEmpty) return;
    Navigator.of(context).popUntil((r) => r.isFirst);
    Navigator.push(context, MaterialPageRoute(
        builder: (_) => ChatPage(store: store, peerId: id, openFile: openFile, deleteItem: deleteItem, initialText: text)));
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

  /// TV: pilih file dengan pemilih milik LanDrop, lalu perangkat tujuan. Kemajuannya tampil di daftar.
  Future<void> _sendFromTv() async {
    final items = await pickTvFiles(context, store);
    if (items == null || items.isEmpty || !mounted || _shareOpen) return;
    final peer = await _pickPeer(items);
    if (peer != null) await _sendItems(peer, items);
  }

  Future<void> _sendItems(Map peer, List items) =>
      core.invokeMethod('send', {'peer': peer['id'], 'uris': [for (final f in items) f['uri']]});

  bool _shareOpen = false;

  /// Dibuka dari Bagikan → LanDrop: pilih perangkat tujuan lalu kirim.
  Future<bool> _handleShare() async {
    if (_shareOpen) return true;
    final r = await core.invokeMethod<String>('shared');
    if (r == null || !mounted) return false;
    final items = jsonDecode(r) as List;
    if (items.isEmpty) return false;
    final peer = await _pickPeer(items);
    if (peer == null) return true;
    final id = peer['id'] as String;
    if (items.first['text'] != null) {
      _openChat(id, items.first['text'] as String);
    } else {
      await _sendItems(peer, items);
      if (store.isPhone) _openChat(id);
    }
    return true;
  }

  Future<Map?> _pickPeer(List items) async {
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
                        : items.first['dir'] == true
                        ? tr('Send this folder to…', 'Kirim folder ini ke…')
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
                    autofocus: !store.isPhone && identical(p, peers.first),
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
    return peer;
  }
}

/// Pemilih file di TV; null kalau dibatalkan.
Future<List?> pickTvFiles(BuildContext context, Store store) => Navigator.push<List>(context, MaterialPageRoute(
    builder: (_) => SendPicker(saveDir: '${store.s['save_dir'] ?? ''}', allFiles: store.s['all_files'] == true)));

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
            _label(tr('New devices', 'Perangkat baru')),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: s['ask_new'] == true,
              onChanged: (v) => core.invokeMethod('setAskNew', {'on': v}).then((_) => widget.store.refresh()),
              title: Text(tr('Ask before accepting from new devices', 'Tanya dulu sebelum menerima dari perangkat baru')),
              subtitle: Text(
                  tr('A device that has never sent anything here must be allowed first. Allowed devices are not asked again.',
                      'Perangkat yang belum pernah mengirim ke sini harus diizinkan dulu. Yang sudah diizinkan tidak ditanya lagi.'),
                  style: const TextStyle(color: muted)),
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
        actionsOverflowAlignment: OverflowBarAlignment.center,
        actions: [
          if (image != null && deviceKind != 'tv')
            FilledButton.icon(
              icon: const Icon(Icons.download_rounded),
              label: Text(tr('Save image', 'Simpan gambar')),
              onPressed: () async {
                final ok = await core.invokeMethod<bool>('saveAsset', {'asset': image, 'name': 'QRIS-Sandy-Mind.jpg'}).catchError((_) => false);
                if (!c.mounted) return;
                ScaffoldMessenger.of(c).showSnackBar(SnackBar(
                    persist: false,
                    content: Text(ok == true
                        ? tr('Saved to Gallery (Pictures/Sandy Mind). Open it from your e-wallet app\'s QR scanner.',
                            'Tersimpan di Galeri (Pictures/Sandy Mind). Buka dari menu scan QR di aplikasi e-wallet.')
                        : tr('Could not save the image.', 'Gagal menyimpan gambar.'))));
              },
            ),
          FilledButton.tonal(autofocus: true, onPressed: () => Navigator.pop(c), child: Text(tr('Close', 'Tutup'))),
        ],
      ),
    );
  }

  /// HP: buka di browser. TV (tanpa browser) atau gagal: tampilkan QR untuk discan pakai HP.
  Future<void> _link(BuildContext context, String title, String url) async {
    if (deviceKind != 'tv') {
      final ok = await core.invokeMethod<bool>('openUrl', {'url': url}).catchError((_) => false);
      if (ok == true) return;
    }
    if (context.mounted) _scan(context, title, link: url);
  }

  Widget _btn(BuildContext context, {required Widget child, required VoidCallback onTap, Color? bgColor, Color? fg}) {
    return SizedBox(
      width: double.infinity,
      height: 48,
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
      insetPadding: const EdgeInsets.symmetric(vertical: 12, horizontal: 20),
      child: SizedBox(
        width: 440,
        child: SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(24, 20, 24, 14),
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
                onTap: () => _link(context, 'Sandy Mind Website', 'https://sandymind.my.id'),
                child: const Text.rich(
                  TextSpan(children: [
                    TextSpan(text: '🌐  Website  ', style: TextStyle(fontWeight: FontWeight.w600)),
                    TextSpan(text: 'sandymind.my.id', style: TextStyle(color: muted, fontWeight: FontWeight.normal)),
                  ]),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                )),
            const SizedBox(height: 8),
            _btn(context,
                bgColor: const Color(0xFFFAAE2B),
                fg: const Color(0xFF1D2330),
                onTap: () => _link(context, tr('Support via Saweria', 'Dukung via Saweria'), 'https://saweria.co/sandymind'),
                child: Text('☕  ${tr('Support via Saweria', 'Dukung via Saweria')}', style: const TextStyle(fontWeight: FontWeight.w600))),
            const SizedBox(height: 8),
            _btn(context,
                bgColor: const Color(0xFFE8232F),
                onTap: () => _scan(context, tr('Support via QRIS', 'Dukung via QRIS'), image: 'assets/qris.jpg'),
                child: Text('📱  ${tr('Support via QRIS', 'Dukung via QRIS')}', style: const TextStyle(fontWeight: FontWeight.w600))),
            const SizedBox(height: 8),
            _btn(context,
                onTap: () {
                  final nav = Navigator.of(context);
                  nav.pop();
                  checkUpdate(nav.context, manual: true);
                },
                child: Text('🔄  ${tr('Check for updates', 'Cek pembaruan')}', style: const TextStyle(fontWeight: FontWeight.w600))),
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
