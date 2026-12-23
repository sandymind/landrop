// Screenshot README dengan data contoh (tanpa data asli):
//   flutter test tool/screenshots.dart --dart-define=PHOTO=C:/path/foto.jpg
import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:landrop/main.dart';

const photo = String.fromEnvironment('PHOTO');
const fonts = String.fromEnvironment('FONTS'); // opsional: Roboto yang punya simbol ✓ dan →
int at(int h, int m) {
  final n = DateTime.now();
  return DateTime(n.year, n.month, n.day, h, m).millisecondsSinceEpoch;
}

Map file(String id, String peer, String from, String name, int size, String mime, int ts, {bool out = false}) => {
      'id': id, 'peer': peer, 'from': from, 'type': 'file', 'dir': out ? 'out' : 'in', 'name': name, 'size': size,
      'mime': mime, 'ts': ts, 'status': out ? 'sent' : 'received', 'path': photo,
    };
Map text(String id, String peer, String from, String t, int ts, {bool out = false}) =>
    {'id': id, 'peer': peer, 'from': from, 'type': 'text', 'dir': out ? 'out' : 'in', 'text': t, 'ts': ts, 'status': out ? 'sent' : 'received'};

Map state(String kind, String name, List peers, List history) => {
      'version': '1.7.1', 'kind': kind, 'name': name, 'host': '', 'key': '', 'save_dir': '/storage/USB/LanDrop',
      'dir_status': 'ok', 'usb': '', 'all_files': true, 'overlay': true, 'ips': ['192.168.1.22'],
      'link': 'https://github.com/sandymind/landrop', 'history': history, 'peers': peers, 'phones': [], 'blocked': {}, 'ask_new': false, 'asking': [],
    };

final laptop = {'id': 'p1', 'name': 'My laptop', 'host': 'Windows', 'ip': '192.168.1.20', 'kind': 'laptop'};
final office = {'id': 'p4', 'name': 'Office laptop', 'host': 'Windows', 'ip': '192.168.1.21', 'kind': 'laptop'};
final tv = {'id': 'p2', 'name': 'Living Room TV', 'host': 'Android TV', 'ip': '192.168.1.22', 'kind': 'tv'};
final phone = {'id': 'p3', 'name': 'My phone', 'host': 'Android', 'ip': '192.168.1.23', 'kind': 'phone'};

Future<void> font(String family, List<String> files) async {
  final l = FontLoader(family);
  for (final f in files) {
    l.addFont(Future.value(ByteData.sublistView(File(f).readAsBytesSync())));
  }
  await l.load();
}

Future<void> shot(WidgetTester t, GlobalKey key, String name) async {
  await t.runAsync(() async {
    for (final e in find.byType(Image).evaluate()) {
      await precacheImage((e.widget as Image).image, e).timeout(const Duration(seconds: 2), onTimeout: () {});
    }
  });
  for (var i = 0; i < 5; i++) {
    await t.pump(const Duration(milliseconds: 200));
  }
  await t.runAsync(() async {
    final img = await (key.currentContext!.findRenderObject()! as RenderRepaintBoundary).toImage(pixelRatio: 2);
    final b = await img.toByteData(format: ui.ImageByteFormat.png);
    File('../docs/img/$name.png').writeAsBytesSync(b!.buffer.asUint8List());
  });
}

void main() {
  late Map current;
  setUpAll(() async {
    final d = '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts';
    await font('Roboto', [for (final w in ['regular', 'medium', 'bold']) '${fonts.isEmpty ? d : fonts}/Roboto-$w.ttf']);
    await font('MaterialIcons', ['$d/MaterialIcons-Regular.otf']);
  });

  Future<GlobalKey> open(WidgetTester t, Size size, Map s) async {
    current = s;
    t.view.devicePixelRatio = 2;
    t.view.physicalSize = size * 2;
    final m = t.binding.defaultBinaryMessenger;
    m.setMockMethodCallHandler(core, (c) async => switch (c.method) { 'state' => jsonEncode(current), 'checkUpdate' => '{"prompt":false}', _ => null });
    m.setMockMethodCallHandler(const MethodChannel('landrop/events'), (c) async => null);
    final key = GlobalKey();
    // penyegaran berkala Store tidak pernah berhenti: matikan supaya tes bisa selesai
    await runZoned(() => t.pumpWidget(RepaintBoundary(key: key, child: const App())),
        zoneSpecification: ZoneSpecification(createPeriodicTimer: (self, parent, zone, d, f) => parent.createTimer(zone, Duration.zero, () {})));
    for (var i = 0; i < 8; i++) {
      await t.pump(const Duration(milliseconds: 600));
    }
    final about = find.byType(AboutBox);
    if (about.evaluate().isNotEmpty) Navigator.of(t.element(about)).pop(); // popup Tentang saat pertama dibuka
    await t.pump(const Duration(seconds: 1));
    return key;
  }

  testWidgets('phone', (t) async {
    final k = await open(t, const Size(390, 780), state('phone', 'My phone', [laptop, tv, office], [
      text('4', 'p1', 'My laptop', 'Got them, thanks!', at(9, 16)),
      file('3', 'p1', 'My laptop', 'sunset.jpg', 1204224, 'image/jpeg', at(9, 14)),
      file('2', 'p1', 'My laptop', 'Holiday video.mp4', 1288490188, 'video/mp4', at(9, 12), out: true),
      text('1', 'p1', 'My laptop', 'Sending the holiday video now', at(9, 11), out: true),
      text('5', 'p2', 'Living Room TV', 'Movie night!', at(8, 40), out: true),
      text('6', 'p4', 'Office laptop', 'Slides are ready', at(8, 21)),
    ]));
    await shot(t, k, 'phone-devices');
    // foto dimuat dulu di luar waktu tiruan, supaya sudah ada saat chat digambar
    await t.runAsync(() => precacheImage(ResizeImage(FileImage(File(photo)), width: 440), t.element(find.byType(Home))));
    await t.tap(find.text('My laptop'));
    for (var i = 0; i < 4; i++) {
      await t.pump(const Duration(milliseconds: 300));
    }
    await shot(t, k, 'phone-chat');
    await t.pumpWidget(const SizedBox());
  });

  testWidgets('tv', (t) async {
    final k = await open(t, const Size(960, 540), state('tv', 'Living Room TV', [laptop, phone], [
      file('1', 'p3', 'My phone', 'Holiday video.mp4', 1288490188, 'video/mp4', at(19, 32)),
      file('2', 'p3', 'My phone', 'sunset.jpg', 1204224, 'image/jpeg', at(19, 30)),
      file('3', 'p1', 'My laptop', 'Movie night.mkv', 3328599654, 'video/x-matroska', at(18, 5)),
      file('4', 'p1', 'My laptop', 'Birthday.mp4', 734003200, 'video/mp4', at(17, 48)),
    ]));
    await shot(t, k, 'tv');
    await t.pumpWidget(const SizedBox());
  });
}
