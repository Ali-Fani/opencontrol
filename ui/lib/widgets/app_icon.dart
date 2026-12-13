import 'package:material_ui/material_ui.dart';

import '../services/api_client.dart';

class AppIcon extends StatelessWidget {
  const AppIcon({
    super.key,
    required this.binaryId,
    this.size = 20,
    this.isSigned = true,
    this.baseUrl = 'http://127.0.0.1:47621/api/v1',
  });

  final int? binaryId;
  final double size;
  final bool isSigned;
  final String baseUrl;

  @override
  Widget build(BuildContext context) {
    final fallback = Icon(
      Icons.apps_rounded,
      size: size,
      color: isSigned ? const Color(0xFF94A3B8) : Colors.amber,
    );

    if (binaryId == null || binaryId! <= 0) {
      return SizedBox(width: size, height: size, child: fallback);
    }

    return SizedBox(
      width: size,
      height: size,
      child: ClipRRect(
        borderRadius: BorderRadius.circular(4),
        child: Image.network(
          '$baseUrl/binaries/$binaryId/icon',
          headers: OpenControlApiClient.cachedAuthToken != null
              ? {'Authorization': 'Bearer ${OpenControlApiClient.cachedAuthToken}'}
              : null,
          width: size,
          height: size,
          fit: BoxFit.contain,
          filterQuality: FilterQuality.medium,
          errorBuilder: (_, __, ___) => fallback,
        ),
      ),
    );
  }
}
