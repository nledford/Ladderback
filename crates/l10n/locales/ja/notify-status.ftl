### Default notifications about retries and machine connectivity.

# $plan: the plan's ID, or the operation's ID when it has no plan.
# $code: the failure's code, or none when unknown.
# $attempt: which retry this is; $attempts: the maximum number of retries.
# $at: when the retry runs, in UTC; the zone's name follows it.
notify-backup-retrying = { $plan } のバックアップに失敗しました（{ $code }）。再試行は { $attempts } 回のうち { $attempt } 回目を { DATETIME($at) } { DATETIME($at, timeZoneName: "short") } に実行します。

# $plan: the plan's ID.
# $at: when the backup was to run, in UTC; the zone's name follows it.
notify-backup-missed = { DATETIME($at) } { DATETIME($at, timeZoneName: "short") } に実行する予定だった { $plan } のバックアップは実行されず、埋め合わせも行われません。

# $machine: the hostname the machine paired under.
# $since: when it went offline, in UTC; the zone's name follows it.
notify-machine-offline = { -machine } { $machine } は { DATETIME($since) } { DATETIME($since, timeZoneName: "short") } からオフラインです。

# $machine: the hostname the machine paired under.
# $at: when it came back online, in UTC; the zone's name follows it.
notify-machine-online = { -machine } { $machine } は { DATETIME($at) } { DATETIME($at, timeZoneName: "short") } にオンラインに戻りました。

# $machine: this machine's hostname.
# $since: when the hub last answered, in UTC; the zone's name follows it.
notify-hub-unreachable = { -machine } { $machine } は { DATETIME($since) } { DATETIME($since, timeZoneName: "short") } から{ -hub }に接続できていません。

# $machine: this machine's hostname.
# $at: when it reached the hub again, in UTC; the zone's name follows it.
notify-hub-reachable = { -machine } { $machine } は { DATETIME($at) } { DATETIME($at, timeZoneName: "short") } に{ -hub }に再び接続しました。

# $machine: this machine's hostname.
# $since: when the hub first refused its build in this streak, in UTC; the zone's name follows it.
notify-hub-refused = { -machine } { $machine } の{ -hub }は { DATETIME($since) } { DATETIME($since, timeZoneName: "short") } からこのマシンのビルドを拒否しています。どちらかをアップグレードする必要があります。どちらをアップグレードするかは{ -machine }のページに表示されます。

### Short titles of those notifications.

notify-title-backup-retrying = バックアップを再試行します
notify-title-backup-missed = バックアップが実行されませんでした
notify-title-machine-offline = マシンがオフラインです
notify-title-machine-online = マシンがオンラインに戻りました
notify-title-hub-unreachable = ハブに接続できません
notify-title-hub-reachable = ハブに再び接続しました
notify-title-hub-refused = ハブがこのマシンのビルドを拒否しています
