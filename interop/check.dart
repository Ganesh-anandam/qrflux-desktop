import 'dart:io';
import 'dart:convert';

import 'package:ftpconnect/ftpconnect.dart';

import 'server.dart';

Future<void> main(List<String> args) async {
  final s = jsonDecode(await stdin.transform(utf8.decoder).join());
  final root = args[1];
  if (args.first == 'get') {
    final client = FTPConnect(
      s['host'],
      port: s['port'],
      user: s['user'],
      pass: s['pass'],
      timeout: 15,
    );
    await client.connect();
    for (final f in s['files']) {
      await client.downloadFile(
        f['name'],
        File("$root/out-${f['name']}"),
        onProgress: (a, b, c) {},
      );
    }
    await client.disconnect();
  } else {
    final server = StreamFtpServer(
      port: s['port'],
      username: s['user'],
      password: s['pass'],
      localIp: s['host'],
      files: [
        for (final f in s['files'])
          FtpTransferFile(
            name: f['name'],
            size: f['size'],
            path: "$root/${f['name']}",
          ),
      ],
    );
    await server.start();
    File('$root/ready').writeAsStringSync('ready');
    await Future.delayed(Duration(seconds: 30));
    exit(0);
  }
}
