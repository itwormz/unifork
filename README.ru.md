<p align="center">
  <img src="assets/brand/unifork/logo.svg" width="144" alt="Логотип UniFork">
</p>

<h1 align="center">UniFork</h1>

<p align="center">
  <b>Наглядная маршрутизация между VPN для шлюзов UniFi</b>
</p>

<p align="center">

🇬🇧 [English](README.md) · 🇷🇺 **Русский**

[![Последний выпуск](https://img.shields.io/github/v/release/itwormz/unifork?sort=semver&label=release&color=626bdf&logo=github)](https://github.com/itwormz/unifork/releases)
[![Тесты](https://github.com/itwormz/unifork/actions/workflows/tests.yml/badge.svg)](https://github.com/itwormz/unifork/actions/workflows/tests.yml)
[![Лицензия: MIT](https://img.shields.io/badge/license-MIT-2ea44f)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-dea584?logo=rust&logoColor=white)](Cargo.toml)
[![Svelte 5](https://img.shields.io/badge/Svelte-5-ff3e00?logo=svelte&logoColor=white)](ui/package.json)
[![Docker image](https://img.shields.io/badge/docker-ghcr.io%2Fitwormz%2Funifork-2496ED?logo=docker&logoColor=white)](https://github.com/itwormz/unifork/pkgs/container/unifork)

</p>

UniFork показывает на одной карте, какие устройства куда ходят и через какой выход: WAN или один из ваших VPN. Маршруты меняются прямо на карте, а UniFork записывает их в шлюз как правила policy-based routing UniFi. Домены и списки адресов UniFork разрешает сам, поэтому маршрутизация по доменам не зависит от DNS UniFi.

**💜 Поддержать разработку**

[![Спонсировать на GitHub](https://img.shields.io/badge/Sponsor%20on%20GitHub-ea4aaa?logo=githubsponsors&logoColor=white)](https://github.com/sponsors/itwormz)
[![Пожертвовать криптовалютой](https://img.shields.io/badge/Donate%20with%20crypto-5b5bd6)](https://nowpayments.io/donation/itworm)

![Карта маршрутов](docs/screenshots/map-dark.ru.png)

## ✨ Возможности

- 🗺️ **Карта маршрутов.** Группы устройств, направления и выходы WAN и VPN на одном экране. Существующие маршруты UniFi загружаются при первом запуске.
- 🌐 **Домены и списки без DNS UniFi.** UniFork разрешает домены через выбранные вами DNS-серверы и скачивает списки адресов по HTTPS-ссылке. Адреса обновляются по времени жизни DNS-записей, резкие изменения задерживаются до проверки, любую версию можно вернуть.
- 🔐 **Выходы через VPN.** Клиенты WireGuard и OpenVPN, переключение между несколькими выходами в заданном порядке, Kill Switch и проверка публичного IP каждого выхода.
- 📝 **Изменения под контролем.** Правки остаются черновиками до **«Применить»**. План применения показывает каждое изменение в роутере и останавливается, если те же правила уже поменяли в UniFi.
- 🔁 **Изменения в UniFi.** Правила, которые изменили, удалили или добавили в UniFi, UniFork принимает к себе. Если адреса, которые ведёт UniFork, правят вручную, UniFork спрашивает, оставить их или вернуть отслеживаемые.
- ⚠️ **Пересечения.** Если два направления отправляют одни и те же устройства к одним и тем же адресам через разные выходы, об этом предупреждают карта и план применения.
- 💾 **Резервные копии.** Копии по расписанию и перед применением, обновлением и восстановлением. Экспорт и импорт настроек между установками.
- 🔄 **Обновления.** Уведомления о новых выпусках. Установка через systemd обновляется сама после проверки подписи выпуска.
- 🌍 Русский и английский интерфейс (по умолчанию язык браузера), светлая и тёмная темы.

<details>
<summary>📸 Ещё скриншоты</summary>

![Карта маршрутов в светлой теме](docs/screenshots/map-light.ru.png)
![Настройки данных](docs/screenshots/settings-data.ru.png)

</details>

## 📋 Требования

- Шлюз UniFi и ключ API из UniFi Network.
- Linux на x86_64 или ARM64 с Docker Compose 2.30 и новее или с systemd.

## 🚀 Быстрый старт

1. В UniFi Network откройте **Settings → Control Plane → Integrations** и создайте ключ API.
2. Получите хеш пароля для входа в UniFork. Команда дважды спросит пароль и выведет хеш:

   ```sh
   docker run --rm -it ghcr.io/itwormz/unifork:latest hash-password
   ```

3. Создайте `unifork.env` с тремя значениями:

   ```sh
   UNIFORK_CONTROLLER_URL=https://192.0.2.1
   UNIFORK_CONTROLLER_API_KEY=ваш-ключ-api
   UNIFORK_ADMIN_PASSWORD_HASH='$argon2id$v=19$m=19456,t=2,p=1$…'
   ```

   Хеш оставьте в одинарных кавычках: Docker Compose читает каждый `$` вне них как переменную, предупреждает, что `argon2id`, `v` и `m` не заданы, и выбрасывает эти части. То же, если значения передаёт в Compose через `.env` Komodo, Portainer или похожий инструмент: хеш в кавычках и `env_file: .env`.

4. Запустите UniFork с [файлом Docker Compose](#-docker) ниже: `docker compose up -d`.
5. Откройте `https://<host>:4188` и войдите под `admin`. Если сертификат UniFi самоподписанный, сверьте показанный отпечаток и подтвердите его в UniFork.

При `UNIFORK_TLS=off` сверьте отпечаток из журнала службы и задайте его через `UNIFORK_CONTROLLER_FINGERPRINT`.

## 📦 Установка

### 🐳 Docker

```yaml
services:
  unifork:
    image: ghcr.io/itwormz/unifork:latest
    env_file: unifork.env
    network_mode: host
    volumes:
      - unifork-data:/var/lib/unifork
    read_only: true
    cap_drop: [ALL]
    security_opt: [no-new-privileges:true]
    restart: unless-stopped

volumes:
  unifork-data:
```

Обновление: `docker compose pull && docker compose up -d`.

Выпуски есть и на Docker Hub как `itwormz/unifork` — тот же подписанный образ, что на GHCR.

#### Данные в папке на хосте

UniFork работает с uid 65532. Если папку на хосте создаёт Docker, она принадлежит root, и UniFork останавливается при запуске с подсказкой. Отдайте папку UniFork:

```sh
sudo chown -R 65532:65532 /srv/unifork
```

Или создайте папку от своего пользователя и добавьте в сервис `user: "<uid>:<gid>"` со значениями из `id -u` и `id -g`. В обоих случаях подключите папку вместо тома: `- /srv/unifork:/var/lib/unifork`.

### 🖥️ Proxmox VE

В консоли узла Proxmox от root:

```bash
bash -c "$(curl -fsSL https://raw.githubusercontent.com/itwormz/unifork/main/proxmox/ct/unifork.sh)"
```

Установщик работает на движке [community-scripts](https://community-scripts.org), меню те же, что в Proxmox VE Helper-Scripts. **Default** создаёт контейнер Debian 13 с DHCP. В **Advanced** можно задать хранилище, мост, VLAN, статический IPv4, DNS, CPU, RAM и размер диска.

Движок один раз на каждом хосте Proxmox спрашивает, отправлять ли анонимную диагностику установки в community-scripts. Ответ хранится в `/usr/local/community-scripts/diagnostics`.

После установки откройте `https://<IP-контейнера>:4188/setup`.

- Настройки: `/etc/unifork/unifork.env`. После правки выполните `systemctl restart unifork`.
- Данные: `/var/lib/unifork`.
- Обновление: в интерфейсе UniFork или командой `update` в контейнере.

### 🐧 Linux с systemd

Скачайте `unifork-<версия>-linux-<x86_64|aarch64>.tar.gz` из [Releases](https://github.com/itwormz/unifork/releases), затем получите хеш пароля и впишите его вместе с остальными значениями в `/etc/unifork/unifork.env`:

```sh
sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin unifork
sudo install -d -m 0755 /opt/unifork /etc/unifork
sudo tar -xzf unifork-*-linux-*.tar.gz -C /opt/unifork --no-same-owner
sudo install -m 0600 /opt/unifork/unifork.env.example /etc/unifork/unifork.env
sudo install -m 0644 /opt/unifork/unifork.service /etc/systemd/system/
/opt/unifork/unifork hash-password
sudoedit /etc/unifork/unifork.env
sudo systemctl daemon-reload
sudo systemctl enable --now unifork
journalctl -u unifork
```

Чтобы UniFork сам устанавливал обновления, отдайте каталог программы пользователю службы: `sudo chown unifork:unifork /opt/unifork /opt/unifork/unifork`. Иначе UniFork только сообщает о новых выпусках. Подробнее — в [описании обновлений](docs/updates.md).

## ⚙️ Настройки

UniFork читает настройки из переменных окружения: `unifork.env` для Docker, `/etc/unifork/unifork.env` для systemd и Proxmox.

| Переменная | По умолчанию | Назначение |
| --- | --- | --- |
| `UNIFORK_CONTROLLER_URL` | обязательная | Адрес шлюза, только `https://`. |
| `UNIFORK_CONTROLLER_API_KEY` | обязательная | Ключ API UniFi. |
| `UNIFORK_ADMIN_PASSWORD_HASH` | обязательная | Хеш пароля для входа из `unifork hash-password`. Пароль — не короче 12 символов. |
| `UNIFORK_CONTROLLER_FINGERPRINT` | — | Отпечаток SHA-256 самоподписанного сертификата шлюза. Нужное значение UniFork пишет в журнал. |
| `UNIFORK_SITE` | `default` | Сайт UniFi. |
| `UNIFORK_ADMIN_USER` | `admin` | Имя для входа. |
| `UNIFORK_BIND` | `0.0.0.0:4188` | Адрес и порт. |
| `UNIFORK_TLS` | `on` | `off` — обычный HTTP для обратного прокси, который сам держит TLS. |
| `UNIFORK_TLS_CERT`, `UNIFORK_TLS_KEY` | — | Свой сертификат и ключ PEM вместо самоподписанного. |
| `UNIFORK_CONTROLLER_CA_FILE` | — | Удостоверяющий центр PEM, подписавший сертификат шлюза, вместо отпечатка. |
| `UNIFORK_DATA_DIR` | `/var/lib/unifork` | База, резервные копии, ключ сессий и сертификат. |

До 0.0.3 переменные шлюза назывались `UNIFORK_URL`, `UNIFORK_TOKEN` и `UNIFORK_CA_FILE`. Старые имена ещё работают, UniFork пишет о них предупреждение в журнал.

## 🔒 Безопасность

- Создайте для ключа API отдельную учётную запись UniFi только с нужными UniFork правами.
- UniFork сам работает по HTTPS, проверяет сертификат шлюза, а ключ сессий и свой сертификат хранит доступными только пользователю службы.
- Телеметрии нет. Кроме шлюза, UniFork обращается только к DNS, вашим спискам, `ifconfig.co` при проверке IP выхода и GitHub при проверке обновлений, которую можно выключить.
- Об уязвимостях сообщайте закрыто, как описано в [политике безопасности](SECURITY.md).

## 🧩 Совместимость

См. [отчёт о совместимости с UniFi](docs/compatibility.ru.md).

## 🛠️ Разработка

### Технологии

| Часть | Технологии |
| --- | --- |
| Сервер | Rust, Tokio, axum |
| Хранение | SQLite (rusqlite) со встроенными резервными копиями |
| Сеть | reqwest и rustls для API UniFi и списков, hickory-resolver для доменов |
| Обновления | sigstore-verify проверяет аттестацию GitHub у выпуска перед установкой |
| Интерфейс | Svelte 5, TypeScript, Vite; встраивается в бинарник через rust-embed |
| Тесты | cargo test, Vitest, Testing Library |

### Структура проекта

```text
.
├── src/
│   ├── model/      # типы маршрутизации и проверки, без других зависимостей
│   ├── store/      # SQLite: черновик, применённое состояние, резервные копии
│   ├── fetch/      # разрешение доменов и загрузка списков
│   ├── driver/     # контракт роутера и драйвер UniFi
│   ├── core/       # план, применение, синхронизация, failover, настройки
│   └── web/        # HTTP-сервер, вход, API v2, обновления
├── ui/             # интерфейс на Svelte
├── tests/          # тесты API на поддельном роутере
├── xtask/          # задачи выпуска и сборки: cargo xtask
├── proxmox/        # установщик для Proxmox VE в формате community-scripts
├── packaging/      # unit для systemd
├── scripts/        # установщик для systemd, скриншоты
└── docs/           # совместимость, обновления, перенос настроек
```

Соберите интерфейс с Node.js 26 и новее, затем программу актуальным Rust. Cargo встраивает `ui/dist` в бинарник.

```sh
(cd ui && npm ci && npm run build)
cargo build --locked
```

Для работы над интерфейсом задайте обязательные переменные, запустите сервер по HTTP на loopback и запустите Vite, он проксирует `/api` на сервер:

```sh
UNIFORK_BIND=127.0.0.1:4188 UNIFORK_TLS=off UNIFORK_DATA_DIR=.local/data cargo run -- serve
(cd ui && npm run dev)
```

Проверки и правила — в [руководстве для участников](CONTRIBUTING.md). Соблюдайте [кодекс поведения](CODE_OF_CONDUCT.md).

## 📄 Лицензия

[MIT](LICENSE). UniFork — независимый проект, не связанный с Ubiquiti Inc. UniFi — товарный знак Ubiquiti Inc.
