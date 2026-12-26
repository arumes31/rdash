# App replay

Build: `sh /repo/compat/servers/run.sh rdash-compat-rdash-open '{port}'`

Passed: 26/29

Fallback rate: not reported by this build

## Distinct differences

| Cases | Id | Where | Kind |
| ---: | --- | --- | --- |
| 2 | `85455478` | `status` | 200→302 |
| 2 | `e24f89af` | `header location` | extra key |
| 1 | `0da8054c` | `header content-type` | text |
| 1 | `6b521040` | `body` | text |
| 1 | `f3a2de59` | `body $` | value |

## Failing cases

### get-stats-plain-item

Arguments: `GET /get_stats/3`

at status (200→302)

status:

```diff
expected 200, got 302
```

at header content-type, line 1, column 1, char 0: expected "⟨a⟩pplication/json", got "⟨t⟩ext/html; charse…"

header content-type:

```diff
- application/json
+ text/html; charset=utf-8
```

at header location (extra key)

header location:

```diff
the original did not send it, the build sent `/login`
```

at body, line 1, column 1, char 0: expected "⟨{⟩\"status\":\"inacti…", got "⟨<⟩!DOCTYPE html>"

body:

```diff
- {"status":"inactive","html":""}
+ <!DOCTYPE html>
+ <html>
+     <head>
+         <meta charset="UTF-8" />
+         <meta http-equiv="refresh" content="0;url='/login'" />
+ 
+         <title>Redirecting to /login</title>
+     </head>
+     <body>
+         Redirecting to <a href="/login">/login</a>.
+     </body>
+ </html>
```

### head-users

Arguments: `HEAD /users`

at status (200→302)

status:

```diff
expected 200, got 302
```

at header location (extra key)

header location:

```diff
the original did not send it, the build sent `/login`
```

### single-speedtest-tracker

Arguments: `GET /single/c106a4464d1b08d0e35edb92ddfabae6f9dc765f`

at body $ (value)

body:

```diff
- {"appid":"c106a4464d1b08d0e35edb92ddfabae6f9dc765f","name":"Speedtest Tracker","website":"https:\/\/github.com\/alexjustesen\/speedtest-tracker","license":"MIT License","description":"This program runs a speedtest check every hour and graphs the results. The back-end is written in Laravel and the front-end uses React. It uses the Ookla's speedtest cli package to get the data and uses Chart.js to plot the results.","enhanced":true,"tile_background":"dark","icon":"speedtesttracker.png","sha":"874f5b83ebf951e478b1d44c343d51de39acb482","class":"App\\SupportedApps\\SpeedtestTracker\\SpeedtestTracker"}
+ {"appid":"c106a4464d1b08d0e35edb92ddfabae6f9dc765f","name":"Speedtest Tracker","website":"https:\/\/github.com\/alexjustesen\/speedtest-tracker","license":"MIT License","description":"This program runs a speedtest check every hour and graphs the results. The back-end is written in Laravel and the front-end uses React. It uses the Ookla\u0027s speedtest cli package to get the data and uses Chart.js to plot the results.","enhanced":true,"tile_background":"dark","icon":"speedtesttracker.png","sha":"874f5b83ebf951e478b1d44c343d51de39acb482","class":"App\\SupportedApps\\SpeedtestTracker\\SpeedtestTracker"}
```
