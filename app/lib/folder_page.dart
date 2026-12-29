// Isi folder yang diterima: telusuri dan buka filenya (sentuh di HP, OK/BACK di remote TV).
import 'dart:convert';

import 'package:flutter/material.dart';

import 'main.dart';

IconData fileIcon(String mime) => mime.startsWith('video/')
    ? Icons.movie_outlined
    : mime.startsWith('image/')
        ? Icons.image_outlined
        : mime.startsWith('audio/')
            ? Icons.music_note_outlined
            : Icons.insert_drive_file_outlined;

bool get _phone => deviceKind == 'phone';

bool isFolder(Map m) => m['folder'] != null;

/// "12 file · 3 MB". Folder yang dikirim berukuran 0 selama isinya masih dibaca.
String fileInfo(Map m) {
  final size = fmtSize((m['size'] as num?) ?? 0);
  if (!isFolder(m)) return size;
  return m['size'] == 0 ? tr('Folder', 'Folder') : '${nFiles(m['folder'])} · $size';
}

String nFiles(Object? n) => tr('$n file${n == 1 ? '' : 's'}', '$n file');

class FolderPage extends StatefulWidget {
  final String path;
  final String title;
  const FolderPage({super.key, required this.path, required this.title});

  @override
  State<FolderPage> createState() => _FolderPageState();
}

class _FolderPageState extends State<FolderPage> {
  List? items; // null = sedang dibaca
  bool missing = false;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    final r = await core.invokeMethod<String>('files', {'path': widget.path});
    if (!mounted) return;
    setState(() {
      missing = r == null;
      items = r == null ? [] : jsonDecode(r) as List;
    });
  }

  Future<void> _open(Map it) async {
    if (it['dir'] == true) {
      Navigator.push(context, MaterialPageRoute(builder: (_) => FolderPage(path: '${it['path']}', title: '${it['name']}')));
      return;
    }
    final r = await core.invokeMethod<String>('openPath', {'path': it['path']});
    if (!mounted || r == 'ok') return;
    ScaffoldMessenger.of(context).showSnackBar(SnackBar(
        content: Text(r == 'missing'
            ? tr('File not found (flash drive unplugged?)', 'File tidak ditemukan (flashdisk dicabut?)')
            : tr('No app can open this file', 'Tidak ada aplikasi untuk membuka file ini'))));
  }

  @override
  Widget build(BuildContext context) {
    final list = items;
    return Scaffold(
      appBar: AppBar(backgroundColor: panel, title: Text(widget.title, overflow: TextOverflow.ellipsis)),
      body: list == null
          ? const Center(child: CircularProgressIndicator())
          : list.isEmpty
              ? Center(
                  child: Text(
                      missing
                          ? tr('Folder not found (flash drive unplugged?)', 'Folder tidak ditemukan (flashdisk dicabut?)')
                          : tr('This folder is empty', 'Folder ini kosong'),
                      style: const TextStyle(color: muted)))
              : ListView.builder(
                  padding: EdgeInsets.symmetric(horizontal: _phone ? 0 : 40, vertical: 8),
                  itemCount: list.length,
                  itemBuilder: (c, i) {
                    final it = list[i] as Map;
                    final dir = it['dir'] == true;
                    return ListTile(
                      autofocus: i == 0 && !_phone,
                      leading: Icon(dir ? Icons.folder : fileIcon('${it['mime']}'), size: 28, color: dir ? Colors.amber.shade300 : null),
                      title: Text('${it['name']}', maxLines: 2, overflow: TextOverflow.ellipsis, style: TextStyle(fontSize: _phone ? 15 : 18)),
                      subtitle: dir ? null : Text(fmtSize(it['size'] as num), style: const TextStyle(color: muted)),
                      onTap: () => _open(it),
                    );
                  },
                ),
    );
  }
}
