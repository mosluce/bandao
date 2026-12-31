import 'package:flutter_test/flutter_test.dart';

import 'package:bandao_app/features/checkin/presentation/history_screen.dart';

void main() {
  group('formatLocationLine', () {
    test('shows what the worker wrote, then where the server placed them', () {
      expect(
        formatLocationLine(
          manualLabel: '甲工地',
          regionName: '臺北市信義區市府路',
          lat: 25.0375,
          lng: 121.5637,
        ),
        '甲工地, 臺北市信義區市府路',
      );
    });

    test('label alone when the region is missing', () {
      // Reverse geocoding is fail-soft, so region can legitimately be null.
      expect(
        formatLocationLine(
          manualLabel: '甲工地',
          regionName: null,
          lat: 25.0375,
          lng: 121.5637,
        ),
        '甲工地',
      );
    });

    test('region alone for events recorded before labels existed', () {
      expect(
        formatLocationLine(
          manualLabel: null,
          regionName: '臺北市信義區市府路',
          lat: 25.0375,
          lng: 121.5637,
        ),
        '臺北市信義區市府路',
      );
    });

    test('coordinates when neither exists', () {
      expect(
        formatLocationLine(
          manualLabel: null,
          regionName: null,
          lat: 25.0375,
          lng: 121.5637,
        ),
        '25.0375, 121.5637',
      );
    });

    test('blank strings count as absent, not as content', () {
      expect(
        formatLocationLine(
          manualLabel: '   ',
          regionName: '',
          lat: 25.0375,
          lng: 121.5637,
        ),
        '25.0375, 121.5637',
      );
    });

    test('a pending local row shows its label before the region arrives', () {
      // The worker typed the label on this device; the server has not
      // geocoded the event yet, so the region follows after sync.
      expect(
        formatLocationLine(
          manualLabel: '乙工地',
          regionName: null,
          lat: 25.0375,
          lng: 121.5637,
        ),
        '乙工地',
      );
    });
  });
}
