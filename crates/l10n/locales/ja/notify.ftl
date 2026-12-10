### Default notification text for backup and maintenance events.

# $plan: the plan's ID, or the operation's ID when it has no plan.
notify-backup-started = { $plan } のバックアップを開始しました。

# $plan: the plan's ID, or the operation's ID when it has no plan.
notify-backup-succeeded = { $plan } のバックアップが成功しました。

# $plan: the plan's ID, or the operation's ID when it has no plan.
notify-backup-warning = { $plan } のバックアップは警告付きで成功しました。警告の内容は履歴で確認できます。

# $plan: the plan's ID, or the operation's ID when it has no plan.
# $code: the failure's code, or none when unknown.
notify-backup-failed = { $plan } のバックアップに失敗しました（{ $code }）。

# $repository: the repository's alias, or the operation's ID when none is known.
# $code: the failure's code, or none when unknown.
notify-forget-failed = { $repository } の古い{ -snapshot }の削除に失敗しました（{ $code }）。

# $repository: the repository's alias, or the operation's ID when none is known.
# $code: the failure's code, or none when unknown.
notify-prune-failed = { $repository } の不要データの回収に失敗しました（{ $code }）。

# $repository: the repository's alias, or the operation's ID when none is known.
# $code: the failure's code, or none when unknown.
notify-check-failed = { $repository } の検査に失敗しました（{ $code }）。

# $repository: the repository's alias, or the operation's ID when none is known.
# $code: the failure's code, or none when unknown.
notify-restore-failed = { $repository } からのファイルの復元に失敗しました（{ $code }）。

### Short titles of those notifications.

notify-title-backup-started = バックアップを開始しました
notify-title-backup-succeeded = バックアップが成功しました
notify-title-backup-warning = バックアップが警告付きで完了しました
notify-title-backup-failed = バックアップに失敗しました
notify-title-forget-failed = 古い{ -snapshot }の削除に失敗しました
notify-title-prune-failed = 不要データの回収に失敗しました
notify-title-check-failed = 検査に失敗しました
notify-title-restore-failed = 復元に失敗しました
