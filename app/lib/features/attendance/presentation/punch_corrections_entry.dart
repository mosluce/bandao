import 'package:flutter/material.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';

import '../../../app/router.dart';
import '../../../l10n/app_localizations.dart';
import '../state/attendance_provider.dart';

/// Home-screen way in to punch anomalies. Hidden unless the Org uses
/// attendance; stays reachable when the count cannot be loaded.
class PunchCorrectionsEntry extends ConsumerWidget {
  const PunchCorrectionsEntry({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    if (ref.watch(attendanceUserProvider) == null) {
      return const SizedBox.shrink();
    }
    final l10n = AppLocalizations.of(context);
    final count =
        ref.watch(attendanceProvider).valueOrNull?.openAnomalies.length ?? 0;
    final color = count > 0 ? Theme.of(context).colorScheme.error : null;
    return Padding(
      padding: const EdgeInsets.only(bottom: 16),
      child: Card(
        margin: EdgeInsets.zero,
        child: ListTile(
          leading: Icon(
            count > 0 ? Icons.error_outline : Icons.edit_calendar_outlined,
            color: color,
          ),
          title: Text(l10n.punchTitle),
          subtitle: Text(
            count > 0 ? l10n.punchEntryCount(count) : l10n.punchEntryNone,
          ),
          trailing: const Icon(Icons.chevron_right),
          onTap: () => context.push(AppRoutes.punchCorrections),
        ),
      ),
    );
  }
}
