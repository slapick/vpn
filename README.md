# SlapVPN

Клиент VPN/прокси для **Windows 10/11 (x86_64)** на **Tauri 2 + Svelte 5 + Rust**, который
управляет несколькими подписками, генерирует конфигурацию **sing-box** и запускает ядро как
отдельный дочерний процесс (sidecar).

Код клиента распространяется под **MIT**. sing-box — внешний исполняемый файл под
**GPL-3.0-or-later**, см. раздел «Лицензии».

## Состояние проверки

| Проверка | Результат |
|---|---|
| `cargo test -p vpn-core` | 51 тест, зелёные |
| `cargo test -p vpn-backend` | 11 тестов, зелёные |
| `cargo test -p vpn-desktop` | 3 теста (снимки, merge, Credential Manager), зелёные |
| `cargo clippy -p vpn-core -p vpn-backend --all-targets -- -D warnings` | чисто |
| `cargo fmt --all -- --check` | чисто |
| `svelte-check` + `vite build` | 0 ошибок, бандл собирается |
| `sing-box check` (1.11.15) для proxy- и TUN-конфигураций | конфиг принимается ядром |

> Проверки сгенерированного конфига выполнялись реальным бинарником sing-box 1.11.15
> (`scripts/smoke-test.ps1`), поэтому схема DNS/TUN/rule-set гарантированно совпадает с
> зафиксированной версией ядра.

---

## Скриншоты

![Главный экран](docs/screens/home.png)

| Маршрутизация | Подписки |
|---|---|
| ![Маршрутизация](docs/screens/routing.png) | ![Подписки](docs/screens/subscriptions.png) |

![Настройки](docs/screens/settings.png)

> Скриншоты сняты с собранного фронтенда (`vite build`) в headless Chromium с
> замоканным Tauri-мостом — это тот же UI, что видит пользователь в окне приложения.

---

## Возможности

| Область | Что реализовано |
|---|---|
| Подписки | несколько подписок, автоопределение формата (sing-box JSON / base64-список ссылок), объединение, разрешение конфликтов имён, ручное и автоматическое обновление, история снимков (5 шт.), `subscription-userinfo` → трафик и срок на главной |
| Протоколы | vless (включая reality), vmess, shadowsocks, trojan, hysteria2; импорт любых проксирующих outbound-ов из native JSON |
| Маршрутизация | группы правил с приоритетом (drag-and-drop), правила «процесс / домен / суффикс / IP-CIDR / geoip», per-app split tunneling, dry-run |
| Ядро | bundled `sing-box.exe`, запуск/остановка/reload, остановка через EOF stdin и принудительное завершение через 2 с, живой лог с маскированием секретов |
| TUN | переключатель, `auto_route` + `strict_route`, запрос UAC, остановка со снятием маршрутов |
| DNS | переключатель «DNS через VPN», DoH по умолчанию (`1.1.1.1`), свой сервер |
| Kill-switch | best-effort через Windows Firewall (см. ограничения MVP) |
| UI/UX | тёмная/светлая тема, трей, автозапуск, статистика трафика, журнал с уровнями Info/Debug/Trace и ротацией |
| Секреты | URL подписок — в Windows Credential Manager (`keyring`), в `state.json` не попадают |
| CI | fmt, clippy, тесты, typecheck + build UI, сборка NSIS-установщика, smoke-тест конфига |

---

## Архитектура

```text
┌────────────────────────────────────────────────────────────────────────────┐
│                             SlapVPN (Tauri 2)                              │
│                                                                            │
│  Svelte 5 webview                                                          │
│    Home · Subscriptions · Routing · Settings · Logs                        │
│         │  invoke("command", args) — никакого доступа к fs/процессам       │
│         ▼                                                                  │
│  Tauri commands (apps/desktop/src-tauri/src/commands.rs)                   │
│    app_snapshot · add_subscription · save_groups · start_core · dry_run …  │
│         │                                                                  │
│         ├──────────────► vpn-core  (чистая логика, без I/O)                │
│         │                  model + serde + schema_version                  │
│         │                  subscription::{singbox, links, userinfo}        │
│         │                  config::{generate, validate}                    │
│         │                                                                  │
│         └──────────────► vpn-backend                                       │
│                            CoreBackend (trait)                             │
│                            SingBoxProcessBackend ──────► sing-box.exe      │
│                            LogStore (маскирование, ротация)   (sidecar,    │
│                            TrafficMonitor (Clash API /traffic)  GPL-3.0)   │
│                            firewall (kill switch, netsh)         │         │
│                                                                  ▼         │
│  Windows Credential Manager ◄── URL подписок            mixed-in / tun-in  │
│  %APPDATA%\com.slapick.vpn\  state.json, snapshots/, logs/, singbox/         │
└────────────────────────────────────────────────────────────────────────────┘
```

### Поток «Подключиться»

```text
UI ──toggle_core──► service::start_core
                        │ 1. settings.validate()
                        │ 2. generate(config) → validate(config)
                        │ 3. запись singbox/config.json
                        │ 4. проверка elevation, если tun_enabled
                        ▼
                 SingBoxProcessBackend::start
                        │ spawn: sing-box run -c config.json --disable-color
                        │ stdin/stdout/stderr = pipe, CREATE_NO_WINDOW
                        │ задачи: чтение логов, supervisor(child.wait), readiness probe
                        ▼
                 Clash API 127.0.0.1:9090 (secret) ──► TrafficMonitor (WS /traffic)
```

### Поток «Отключиться»

```text
service::stop_core
   │ 1. firewall::disable()            — чтобы не оставить машину без сети
   │ 2. drop(child.stdin)              — graceful shutdown: sing-box снимает маршруты и DNS
   │ 3. wait ≤ 3 s
   │ 4. если не завершился → taskkill /T /F + предупреждение в журнал
   ▼
status = Stopped
```

Подробное описание слоёв, жизненного цикла ядра и принятых решений — в
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

### Крейты и зависимости

| Крейт / пакет | Роль | Почему |
|---|---|---|
| `vpn-core` | модели, парсеры, генератор конфига, валидатор | без I/O и без async — тестируется юнит-тестами и переиспользуется любым фронтендом |
| `vpn-backend` | `CoreBackend`, процесс sing-box, логи, статистика, firewall | изолирует ОС-специфику; `CoreBackend` позволяет позже добавить встроенное ядро |
| `vpn-desktop` (`apps/desktop/src-tauri`) | Tauri-команды, трей, keyring, UAC | единственная точка привилегированных операций |
| `apps/desktop` | Svelte 5 + Vite | быстрый UI без SSR, runes-реактивность |
| `serde` / `serde_json` | модель ↔ JSON | стандарт, совместимость с sing-box |
| `thiserror` / `anyhow` | ошибки в библиотеках / на границах | явные типы в ядре, простой контекст в командах |
| `tokio` | процесс, сокеты, таймеры | асинхронный супервизор ядра |
| `tokio-tungstenite` | WebSocket `/traffic` | живые скорости без polling HTTP |
| `reqwest` (rustls) | загрузка подписок | без OpenSSL-зависимостей в установщике |
| `keyring` | Windows Credential Manager | секреты не в открытом JSON |
| `tauri-plugin-autostart` | автозапуск | официальный плагин Tauri 2 |
| `windows-sys` | `ShellExecuteW` + проверка elevation | минимум FFI, без сторонних обёрток |

### Формат `state.json`

```json
{
  "schema_version": 1,
  "subscriptions": [
    { "id": "…", "name": "Provider", "enabled": true, "url_hint": "https://provider.example",
      "format": "sing_box_json", "last_updated": 1767225600, "outbound_count": 42,
      "userinfo": { "upload": 1, "download": 2, "total": 3, "expire": 1767225600 } }
  ],
  "routing_groups": [ { "id": "…", "name": "Block", "target": { "block": null }, "rules": [] } ],
  "settings": { "…": "…" }
}
```

URL подписки в файл **не пишется**: только `url_hint` (схема + хост). Снимки подписок лежат в
`snapshots/<id>.json` (последние 5 ревизий).

---

## Сборка

### Требования

- Windows 10/11 x86_64
- [Rust](https://rustup.rs) stable: MSVC-тулчейн + Visual Studio Build Tools («Desktop development with C++»)
  **или** MinGW-w64 (см. раздел «Сборка без Visual Studio»)
- Node.js 20+ и npm
- WebView2 Runtime (в Windows 11 уже установлен)
- PowerShell 7 (или Windows PowerShell 5.1) для скриптов

### Шаги

```powershell
git clone https://github.com/slapick/vpn
cd vpn

# 1. бинарник ядра (GPL-3.0) — не хранится в Git
./scripts/fetch-sing-box.ps1          # pinned 1.11.15, кладёт sidecar в src-tauri/binaries

# 2. зависимости UI
cd apps/desktop
npm ci

# 3. сборка установщика (NSIS) + приложения
npm run tauri build
```

Результат (каталог `target` принадлежит workspace, поэтому он в корне репозитория):

```text
target\release\vpn-desktop.exe                        — само приложение
target\release\bundle\nsis\SlapVPN_0.1.0_x64-setup.exe — установщик
```

### Сборка без Visual Studio (MinGW)

MSVC-тулчейн ставить необязательно: проект собирается и связывается MinGW-w64. Это удобно,
если на машине нет Visual Studio Build Tools.

```powershell
# 1. инструменты (один раз)
winget install BrechtSanders.WinLibs.POSIX.UCRT
rustup toolchain install stable-x86_64-pc-windows-gnu

# 2. ядро и зависимости
./scripts/fetch-sing-box.ps1     # положит sidecar и для msvc-, и для gnu-триплета
cd apps/desktop
npm ci

# 3. сборка (RUSTUP_TOOLCHAIN переопределяет rust-toolchain.toml)
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin;$env:PATH"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
npm run tauri build
```

Проверено на этом репозитории: установщик собирается за ~2 минуты, приложение запускается и
работает (окно + трей + ядро). Для релизных сборок всё же предпочтителен MSVC-путь из CI.

### Готовый установщик из GitHub Actions

Собирать локально не обязательно — CI уже собрал установщик:

```powershell
# через GitHub CLI
gh run download -R slapick/vpn -n slapvpn-installer -D .\dist\installer

# или: Actions → последний успешный run → Artifacts → slapvpn-installer
```

### Разработка

```powershell
cd apps/desktop
npm run tauri dev        # Vite + Tauri, горячая перезагрузка UI
```

Проверки без запуска GUI:

```powershell
cargo fmt --all -- --check
cargo clippy -p vpn-core -p vpn-backend --all-targets -- -D warnings
cargo test -p vpn-core -p vpn-backend
./scripts/smoke-test.ps1        # генерирует конфиг и валидирует его через sing-box check

cd apps/desktop
npm run check                   # svelte-check
npm run build
```

### Переменные окружения

| Переменная | Назначение |
|---|---|
| `VPN_SINGBOX_BIN` | путь к собственному `sing-box.exe` (переопределяет поиск) |
| `RUST_LOG` | фильтр внутреннего трейсинга Tauri-слоя |

---

## Как добавить правило

1. Откройте **Маршрутизация**.
2. Выберите группу (или создайте новую кнопкой «Новая группа правил») и задайте её цель:
   `VPN (proxy)`, `Direct` или `Block`.
3. В строке добавления правила выберите тип, введите значение и нажмите **Добавить**:

   | Тип | Пример | Во что превращается в sing-box |
   |---|---|---|
   | Процесс | `firefox.exe` | `{"process_name": ["firefox.exe"]}` |
   | Домен | `example.com` | `{"domain": ["example.com"]}` |
   | Суффикс | `*.ru` | `{"domain_suffix": [".ru"]}` |
   | IP / CIDR | `10.0.0.0/8` | `{"ip_cidr": ["10.0.0.0/8"]}` |
   | geoip | `geoip:ru` | `{"rule_set": ["geoip-ru"]}` → remote SRS |

4. Порядок групп = приоритет: перетащите карточку за «ручку» слева. Правила внутри группы
   применяются в порядке добавления, но группируются по типу в один route-rule.
5. Нажмите **Сохранить** — конфиг перегенерируется, ядро перезапустится.
6. Перед сохранением полезно нажать **Dry-run** и посмотреть итоговый JSON.

Особые случаи:

- `geoip:private` разворачивается в список приватных CIDR — без сетевого запроса;
- `geoip:ru` тянет `geoip-ru.srs` с базового URL из настроек (можно заменить на зеркало);
- split tunneling (списки «только через VPN» / «только напрямую») имеет приоритет **выше** групп.


---

## Проверка после установки

Ниже — короткий приёмочный сценарий. Нужна настоящая подписка (vless/vmess/ss/trojan/hy2 или
sing-box JSON); для проверки маршрутизации удобно, когда в подписке есть узлы в разных странах.

### 1. Запуск и вид

1. Установите `SlapVPN_0.1.0_x64-setup.exe` (SmartScreen: «Подробнее» → «Выполнить всё равно» —
   установщик не подписан).
2. Запустите **SlapVPN**: окно + иконка в трее, статус «Отключено».

### 2. Подписка

1. **Подписки → Добавить**, вставьте URL, «Добавить».
2. В карточке появятся «N серверов», формат (base64/sing-box JSON) и, если провайдер отдаёт
   `subscription-userinfo`, — полоса трафика и дата окончания.
3. **Маршрутизация → Dry-run**: в JSON должны быть ваши узлы, `selector "proxy"`, `urltest "auto"`,
   правила групп и `dns`.

### 3. Прокси-режим (без прав администратора)

1. На главной выберите сервер и нажмите кнопку питания.
2. Статус → **Connected**; на плитках побегут скорости.
3. Проверка, что трафик реально идёт через прокси:

   ```powershell
   curl.exe -x http://127.0.0.1:2080 https://api.ipify.org    # IP сервера
   curl.exe https://api.ipify.org                              # ваш реальный IP
   ```

### 4. TUN-режим

1. **Настройки** → включите TUN → «Перезапустить с правами администратора» (UAC).
2. Подключитесь. Проверка:

   ```powershell
   Get-NetAdapter | Where-Object InterfaceDescription -match "sing-box"
   curl.exe https://api.ipify.org        # без -x, уже через VPN
   ```

3. Отключитесь — адаптер должен исчезнуть (`Get-NetAdapter` снова пуст), интернет вернуться.

### 5. Split tunneling и правила

1. **Маршрутизация**: включите split tunneling, в «Только напрямую» добавьте `curl.exe`.
2. Подключитесь и повторите `curl.exe -x http://127.0.0.1:2080 https://api.ipify.org` — должен
   вернуться **ваш** IP, а не IP сервера.
3. Для доменов: группа «Direct» с правилом `*.ru` — в dry-run появится
   `{"domain_suffix":[".ru"],"outbound":"direct"}`.

### 6. Kill-switch

1. Включите kill-switch, подключитесь (нужен запуск от администратора).
2. Завершите `sing-box.exe` через Диспетчер задач — клиент покажет ошибку, а исходящий трафик
   будет заблокирован:

   ```powershell
   netsh advfirewall firewall show rule name="VpnClient KillSwitch (block)"
   ```

3. Снимите правило: отключите клиент (или «Отключить» в трее) — правило удаляется автоматически.

### 7. Служебное

| Что | Как проверить |
|---|---|
| Логи | экран «Журнал», переключение уровня Info/Debug/Trace |
| Файлы логов | `%APPDATA%\com.slapick.vpn\logs\client.log` (+ `.1.log` …) |
| Секреты | `cmdkey /list` содержит запись `slapick`; в `state.json` URL нет |
| Автозапуск | включите в настройках, перезайдите в Windows |
| Трей | закройте окно — приложение остаётся в трее, «Quit» завершает процесс |
| Полный сброс | закройте клиент, удалите `%APPDATA%\com.slapick.vpn` |

### Если что-то не работает

- «`sing-box.exe not found`» — запустите `scripts\fetch-sing-box.ps1` (или задайте `VPN_SINGBOX_BIN`).
- «TUN mode requires administrator rights» — перезапустите клиент от администратора.
- Порт занят — смените порт mixed-прокси в настройках (по умолчанию 2080) и перезапустите ядро.
- Подписка не грузится — проверьте URL в браузере; клиент не умеет качать подписку через прокси.

---

## Ограничения MVP

Честный список того, что работает не идеально:

1. **Kill-switch.** Реализован через `netsh advfirewall` (глобальное правило «блокировать весь
   исходящий, кроме sing-box.exe»). Следствия:
   - нужны права администратора; без них переключатель молча не срабатывает (в журнал пишется
     предупреждение);
   - правило остаётся в системе, если процесс убит (это и есть цель), и снимается при следующем
     запуске клиента или штатном отключении;
   - это не WFP-фильтр: IPv6, loopback и уже установленные соединения обрабатываются политикой
     Windows, а не клиентом.

   `TODO:` собственный WFP-драйвер / сервис для настоящего kill-switch.
2. **TUN.** Требует, чтобы **всё приложение** было запущено от администратора — клиент предлагает
   кнопку «Перезапустить с UAC». После закрытия клиента TUN-адаптер исчезает только при корректной
   остановке ядра (закрытие stdin); при жёстком завершении маршруты могут остаться до перезагрузки.
3. **Перезапуск при смене настроек.** У sing-box в нашей схеме нет горячего reload: изменение TUN,
   DNS, правил или порта = stop + start. Туннель прерывается на ~0.5–1 с.
4. **Rule-set.** Поддерживаются только сгенерированные имена (`geoip-<code>`); произвольные
   пользовательские SRS-URL не добавляются. `TODO.`
5. **Версия ядра.** Проект запинен на sing-box **1.11.x**, где ещё действует legacy-формат
   `dns.servers[].address`. Переход на 1.12+ требует нового формата DNS-серверов и
   `route.default_domain_resolver` — `TODO.`
6. **Протоколы.** SIP003-плагины shadowsocks (`obfs-local`, `v2ray-plugin`) не транслируются.
   `TODO.`
7. **Подписки.** Нет прокси для загрузки подписки (если провайдер заблокирован — загрузка не
   пройдёт напрямую). Нет импорта `clash`/`sip008` форматов.
8. **Трей.** Тултип статический, меню не показывает имя активного сервера.
9. **Один пользователь.** Состояние общее для всех сессий Windows пользователя (один профиль).
10. **Windows-only.** Код собирается только под Windows x86_64; `elevate`/`firewall` имеют
    заглушки, но Tauri-бандл настроен на NSIS.

---

## Безопасность

- URL подписок и их токены хранятся в **Windows Credential Manager** (служба `com.slapick.vpn`,
  имя записи = id подписки). В `state.json` остаётся только `scheme://host`.
- Логи маскируют userinfo в URL, query-параметры (`token`, `key`, `password`), UUID и длинные
  токены. Уровень **Trace** пишет сырой вывод ядра без маскирования — включайте осознанно.
- Clash API слушает только `127.0.0.1` и защищён случайным секретом, который генерируется при
  каждом запуске.
- Webview не имеет доступа к файловой системе и процессам: только `invoke` к командам
  (`core:default` + `autostart:default` в capabilities).

---

## CI

`.github/workflows/ci.yml` — три задачи:

1. **rust**: `cargo fmt --check`, `clippy -D warnings`, `cargo test` для `vpn-core` и `vpn-backend`;
2. **frontend**: `npm ci`, `svelte-check`, `vite build`;
3. **tauri**: скачивает pinned sing-box, запускает smoke-тест конфига и собирает NSIS-установщик,
   артефакт `slapvpn-installer`.

---

## Дорожная карта

- [ ] WFP-драйвер для настоящего kill-switch + отдельный сервис автозапуска
- [ ] Горячая смена сервера без перезапуска во всех режимах (сейчас — через Clash API selector)
- [ ] sing-box 1.12+ и новый формат DNS (`type: https`, `default_domain_resolver`)
- [ ] Пользовательские rule-set URL, редактор geosite
- [ ] Импорт Clash YAML / SIP008, экспорт ссылок
- [ ] Группы серверов в UI (urltest-профили, latency-тест)
- [ ] Автообновление приложения (Tauri updater) и подпись установщика
- [ ] Локализация UI (en/ru)
- [ ] Метрики: график скорости за сессию, история подключений

---

## Лицензии

**Код проекта (Rust + Svelte)** — [MIT](LICENSE). Copyright (c) 2026 slapick.

**sing-box** — отдельный исполняемый файл (`sing-box.exe`), распространяется под
**GPL-3.0-or-later**. Он запускается как дочерний процесс (sidecar) и не линкуется с кодом
клиента, поэтому клиент не является производной работой от GPL-3.0. Полный текст лицензии
поставляется вместе с установщиком:

- `src-tauri/resources/licenses/sing-box-GPL-3.0.txt` — полный текст GPL-3.0;
- `THIRD_PARTY_NOTICES.md` — уведомления и ссылки на исходный код sing-box.

`bundle.resources` в `tauri.conf.json` кладёт папку `licenses` в установщик, поэтому текст
лицензии доступен и после установки (`<install dir>\licenses\`).

Исходный код sing-box: https://github.com/SagerNet/sing-box (GPL-3.0-or-later).
Проект не изменяет sing-box и не распространяет его исходники; бинарник скачивается скриптом
`scripts/fetch-sing-box.ps1` из официального релиза.

**Tauri** (MIT/Apache-2.0) и **Svelte** (MIT) совместимы с MIT-лицензией проекта; отдельные
уведомления собраны в `THIRD_PARTY_NOTICES.md` для прозрачности.
