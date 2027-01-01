# 02 · JSON-контракт схеми і протокол Inertia (v1, чернетка; доповнення v1.1 — розд. 8)

> **Status: overview, not normative.** This draft predates most decisions. The normative sources are `schema/*.schema.json`, the fixtures, `docs/decisions.md`, `docs/security.md`, `docs/dashboard.md`, `docs/detail.md`, `docs/columns.md`, `docs/case-dsl.md` and `docs/fixtures.md`; where this file disagrees with them, they win. Section numbers stay stable because schemas, `case.json` `contract` and decisions cite them.

## Errata (XIT-304)

Що в цьому огляді застаріло і де діє правило:

| Розділ | Було | Діє |
|---|---|---|
| 1, 3 | partial reload `only: ['table.rows','table.meta']` | один prop `data` (`page.schema.json`), `only: ["data"]` |
| 2, 2.1, 4 | приклади на старих іменах | замінено валідними прикладами з `fixtures/table/valid/full.json`, `fixtures/table-data/valid/full.json`, `fixtures/form/valid/with-model.json` |
| 2.2 | пресети як `type` на дроті | на дроті лише 10 примітивів; карта пресетів — `docs/columns.md` |
| 4.1 | без `group`, `repeater`, майстра | D121, D122, D123 |
| 6a | замаскована клітинка рядком | клітинка `{masked: true, v}` (`table-data.schema.json`) |
| 7 | `spec/fixtures/<case>`, `expected.protocol.http`, частковий список кейсів, CI-матриця | `docs/fixtures.md`, `docs/case-dsl.md`, `REQUIRED_ACCESS_CASES`; CI лише вручну |
| 8.3 | частковий список кейсів | розд. 7 |

Інші невідповідності вирішуються на користь схем і рішень (банер вище).

Мета: **одна** мова опису таблиць і форм між будь-яким бекендом (PHP, Rust) і **одним** Vue-рендерером.
Джерело правди: репозиторій **`xitekit-spec`** (`schema/*.schema.json`, JSON Schema 2020-12, версіонується semver). Конформність перевіряють фікстури `xitekit-spec/fixtures/**`; **`xitekit-rs`, `xitekit-php` і `xitekit-vue` пінять версію spec (`spec.lock`) і проганяють усі фікстури** (`cargo test`, Pest, Vitest). Шляхи `spec/…` нижче читати як шляхи в `xitekit-spec`. (xitekit-php — у 1.x, поза гейтом 1.0, XIT-241.)

## 1. Принципи

1. **Сервер вирішує, клієнт малює.**
   - Колбеки на зразок `displayUsing`, `displayIf`, `styleUsing`, `canSee`, `isRequiredWhen`, `routeUsing` і `popover(fn)` виконуються на сервері.
   - У схему потрапляють уже обчислені значення, на рівні колонки або на рівні рядка.
2. **Схема ≠ дані.**
   - `schema` (структура) кешується, бо змінюється рідко.
   - `rows` і `meta` (дані) перевантажуються через Inertia partial reload (prop `data`, `only: ["data"]`; `page.schema.json`).
3. **Тип = компонент.** Кожна колонка, фільтр і поле має `type` (`text`, `relation`, `async_select` …). Йому відповідає зареєстрований Vue-компонент. Кастомні типи реєструються через `registerColumn('my-type', Comp)`.
4. **Версіонування.** Поле `$v: 1` у всіх 0.x і 1.x; несумісні зміни до 1.0 відстежує `SPEC_VERSION`, а `$v: 2` зарезервовано для мажору від 2.0.0, що змінює форму payload із `$v` (сторінки, відповіді, що є або містять такий payload, файли кейсів; D98).
5. **Без секретів у схемі.** Policies виконуються на сервері; в схему йдуть лише булеві `can.*`.

## 2. Таблиця

```json
{
  "$v": 1,
  "kind": "table",
  "id": "admin.items",
  "title": "Items",
  "endpoint": "/_xk/table/admin.items",
  "actions": [
    {"backgroundOnly": false, "confirm": "Publish selected items?", "description": "Publish selected items.", "fields": [{"name": "publish_at", "time": true, "type": "datetime"}], "key": "publish", "kind": "action", "realtime": true, "scope": "bulk", "size": 6, "title": "Publish"}
  ],
  "buttons": {
    "global": [{"href": "/admin/items/create", "key": "create", "kind": "link", "scope": "global", "target": "_self", "title": "Create"}],
    "row": [{"icon": "heroicon-o-pencil", "key": "edit", "kind": "modal", "modal": {"form": "admin.items.edit-form", "mode": "modal"}, "scope": "row", "title": "Edit"}, {"confirm": {"danger": true, "message": "It will be hidden from lists.", "title": "Archive item?"}, "key": "archive", "kind": "action", "scope": "row", "title": "Archive"}]
  },
  "can": {
    "create": true,
    "delete": false,
    "restore": false,
    "update": true
  },
  "columns": [
    {"name": "select", "type": "checkbox"},
    {"format": "id", "name": "id", "sortable": true, "title": "ID", "type": "text", "width": 1},
    {"display": "image", "name": "logo", "thumbnail": "thumb", "type": "media"},
    {"class": "font-bold", "name": "name", "sortable": "name", "title": "Name", "type": "text"},
    {"filterable": "brand_id", "modal": {"form": "admin.brands.modal-form"}, "name": "brand", "sortable": "brand_id", "title": "Brand", "type": "relation"},
    {"limit": 5, "many": true, "name": "models", "sortable": "models_count", "title": "Models", "type": "relation"},
    {"decorations": [{"kind": "copy"}, {"icon": "heroicon-o-banknotes", "kind": "icon", "position": "start"}], "format": "money", "formatOptions": {"hideZero": true, "showSign": false}, "name": "price", "sortable": "price_amount", "title": "Price", "type": "text"},
    {"filterable": false, "format": "phone", "mask": {"keep": 4, "kind": "phone"}, "masked": true, "name": "phone", "revealable": true, "searchable": false, "sortable": false, "title": "Phone", "type": "text"},
    {"format": "datetime", "formatOptions": {"pattern": "dd.MM.yyyy HH:mm"}, "name": "createdAt", "sortable": true, "title": "Created", "type": "text"},
    {"name": "actions", "type": "actions"}
  ],
  "filters": [
    {"fillOnCreate": true, "name": "brand_id", "placeholder": "Brands", "resetOnChange": [], "searchable": true, "size": 2, "source": {"options": "brand_id"}, "strategy": "exact", "type": "async_select"}
  ],
  "i18n": "xitekit",
  "pagination": {
    "mode": "numbered",
    "perPage": 25,
    "perPageOptions": [25, 50, 100]
  },
  "search": {
    "allowlist": ["name"],
    "enabled": true,
    "exact": [],
    "fields": ["name"],
    "mode": "hybrid",
    "placeholder": "Search",
    "relations": [],
    "strictToggle": true
  },
  "selectable": true,
  "sort": {
    "allowed": ["id", "name", "brand_id", "models_count", "price_amount", "createdAt"],
    "default": "-id"
  },
  "sortableRows": false
}
```

### 2.1 Дані (окремий prop, partial reload)

```json
{
  "rows": [
    {
      "key": 12,
      "cells": {"brand": {"filter": {"name": "brand_id", "value": 3}, "href": "/admin/items?filter[brand_id]=3", "id": 3, "v": "Acme"}, "createdAt": {"format": "datetime", "text": "02.11.2026 10:11", "v": "2026-11-02T08:11:00Z"}, "id": {"href": null, "v": 12}, "logo": {"media": [{"id": 5, "thumbnail": "/media/5/thumb.png", "url": "/media/5/logo.png"}]}, "models": {"items": [{"color": "gray", "href": "/admin/models/4", "label": "A4"}], "more": 7}, "name": {"highlight": ["Al"], "v": "Alpha Widget"}, "phone": {"masked": true, "v": "•••• •• 4567"}, "price": {"format": "money", "formatted": "$12.50", "v": {"amount": "12.50", "currency": "USD"}}},
      "buttons": ["edit", "archive"],
      "class": "",
      "links": {"open": "/admin/items/12"},
      "selectable": true
    }
  ],
  "meta": {
    "filters": {
      "brand_id": "3",
      "createdAt": {"from": "2026-01-01", "to": "2026-01-31"},
      "tag": [1, 2]
    },
    "ignored": [
      {"param": "filter[nope]", "reason": "unknown"},
      {"param": "sort", "reason": "masked", "value": "-phone"}
    ],
    "lastPage": 1,
    "page": 1,
    "perPage": 25,
    "search": {
      "fields": {},
      "strict": false,
      "term": "al"
    },
    "selection": {
      "count": 0,
      "showSelected": false
    },
    "sort": "-id",
    "total": 1
  }
}
```

`meta.filters` — типізований стан застосованих фільтрів, та сама форма, що й `default` фільтра: `true`/`false` для булевого фільтра без `options`, `value` опції з її типом, цілі числа в межах `safeInteger` або десяткові рядки для дробових значень для `number`/`number_range` (D68), рядки для дат і тексту, рядки як надіслані для `async_select` (`filter[owner]=12` → `"12"`, як `brand_id` вище); застосований сервером `default` теж показується (D36, D38).

Кожна клітинка — **структурований JSON** (`table-data.schema.json#/$defs/cell`: `v`, `text`, `format`, `formatted`, `masked`, `id`, `href`, `class`, `color`, `icon`, `tooltip`, `popover`, `copy`, `filter`, `highlight`, `items`, `more`, `media`, `props`); **сирого HTML у комірках немає** (розд. 8.2). Форматування обчислює сервер (текст, enum, state) або клієнт за `format` (дати, гроші, телефон через `Intl`/libphonenumber); обидва шляхи покриті спільними фікстурами.

### 2.2 Колонки: мапінг типів

> З v1.1 «справжніх» примітивів 10 (`text`, `badge`, `relation`, `media`, `link`, `stack`, `actions`, `checkbox`, `drag_handle`, `component`) + реєстр форматів `text` + композовані декорації; на дроті `type` колонки — лише один із цих примітивів (`column.schema.json`, `docs/columns.md`). Таблиця нижче — **лише карта міграції з PHP**: старі імена в колонці `type` на дроті невалідні, бекенд розгортає їх у примітив з `format`, `display` чи `many` (`docs/columns.md`).

Карта пресетів (PHP-клас → примітив і ключі) і спільні ключі колонки — у `docs/columns.md`; тут вона не дублюється, щоб не розходитися.

### 2.3 Button / Action

Одна модель `command.schema.json` для кнопок і дій: `scope` каже, де команда показується (`global` — тулбар, `row` — рядок, `bulk` — над вибором), `kind` — що вона робить (`link`, `modal`, `action`). `confirm` — ключ верхнього рівня команди; окремого прапорця `global` і вкладеного `action` немає (D43).

```jsonc
// Рядкова action-команда
{ "key": "archive", "scope": "row", "kind": "action", "title": "Архівувати", "icon": "i-heroicons-archive-box",
  "confirm": { "title": "Архівувати?", "message": "Запис зникне зі списків.", "danger": true } }
// → POST {endpoint}/buttons/archive {rowKey} (D39, D40)
// Глобальна action-команда
{ "key": "recalculate", "scope": "global", "kind": "action", "title": "Перерахувати все", "confirm": "Перерахувати всі суми?" }
// → POST {endpoint}/buttons/recalculate {} (D39)
// Посилання і модалка
{ "key": "create", "scope": "global", "kind": "link", "title": "Створити", "href": "/admin/cars/brands/create", "target": "_self" }
{ "key": "edit", "scope": "row", "kind": "modal", "title": "Редагувати", "modal": { "form": "admin.cars.brand-modal-form" } }
// Bulk-дія
{ "key": "publish", "scope": "bulk", "kind": "action", "title": "Опублікувати", "description": "...", "size": 6,
  "fields": [{ "type": "datetime", "name": "publish_at", "time": true }], "backgroundOnly": false, "realtime": true }
```

Рядкові `href` для `link` обчислюються на сервері для кожного рядка. Вони йдуть у `rows[].links[key]`, якщо кнопка залежить від рядка.

`confirm: false` (D87) вимикає діалог; `action` без форми без `confirm` підтверджується діалогом за замовчуванням.

`rows[].confirms[key]` (D96) перефразовує для рядка підтвердження, яке команда й так показує: серверний plain text лише з ключем рядка і незамаскованими значеннями його клітинок, без плейсхолдерів; `danger` і підписи успадковуються від команди, послабити чи прибрати діалог рядок не може. Невалідний запис прибирає команду для цього рядка, невалідний `confirms` — усі підтверджувані команди рядка (D43).

Рендерер (D43): команду, що не проходить `command.schema.json` для свого scope (невідомий ключ на зразок `action`/`global`, `fields`/`backgroundOnly`/`realtime` не на bulk-команді, глобальне посилання без `href`, зіпсований `confirm`), рендерер MUST NOT показувати й запускати — відкидається вся команда, тож підтвердження ніколи не пропускається. `table.can.<key>: false` ховає команду з цим ключем (ключі `can` мають шаблон ключа команди, тож `-` дозволено: `can.mark-paid`); `can` ніколи не показує команду, якої сервер не надіслав; сервер SHOULD просто не надсилати команд, недоступних актору. `rows[].links[key]` має перевагу над `href` команди; наявне, але не `localHref` посилання рядка відкидає команду для цього рядка (без повернення до `href`); рядкова `link`-команда без жодного з них не показується; ключ `links` без команди ігнорується. `confirm: ""` теж показує діалог (лише заголовок); сервер SHOULD NOT надсилати порожній `confirm`. `link` із `confirm`: діалог перед переходом, посилання не віддається як звичайний `<a href>`, що оминає діалог; скасування — нікуди, підтвердження — Inertia-візит `href` у тій самій вкладці або для `target: "_blank"` відкриття з `noopener,noreferrer`.

## 3. Протокол таблиці (Inertia)

| Дія користувача | Запит | Відповідь |
|---|---|---|
| Сторінка, сорт, пошук, фільтр, perPage | `router.get(url, {page, sort, search, filter:{…}, perPage}, {only:['data'], preserveState:true, preserveScroll:true, replace:true})` | Inertia partial props |
| Quick-filter з клітинки | те саме з `filter[x]=id` | |
| `resetTable` | GET без параметрів | сервер знову застосовує `default` фільтрів (D36) |
| Вибір рядків | `POST {endpoint}/selection` `{op: add\|remove\|all\|clear\|toggleShowSelected, keys[]}` (стан у сесії, scope = id + base URL) | `{count, showSelected}` |
| Запуск дії | `POST {endpoint}/actions/{key}` `{fields, background:bool, state?}` → `{runId}` | нерозпізнаний `state` — 422 під ключем команди (D66) |
| Прогрес realtime-дії | `GET {endpoint}/actions/runs/{runId}` (polling 1 с) або Reverb-канал `private-xk.run.{runId}`, подія `xk.run.progress` (D82) | `{done, total, failed, finished}` |
| Рядкова action-кнопка | `POST {endpoint}/buttons/{key}` `{rowKey, return?}` (`buttonRequest`, D40) | див. нижче (D40) |
| Глобальна action-кнопка (`scope: "global"`, `kind: "action"`) | `POST {endpoint}/buttons/{key}` `{return?}` (`globalButtonRequest`, D39, D40) | див. нижче (D40) |
| Drag-сорт | `POST {endpoint}/reorder` `{op:"up"\|"down", key}` (moveUp/moveDown) або `{op:"order", keys}` (`table.schema.json#/$defs/reorderRequest`, D34); з D92/D93 рендерер шле лише `order` з ключами рядків на екрані і лише в порядку за замовчуванням, сервер і далі приймає `up`/`down` | перевірки в порядку D52: 400 (немає `X-Xitekit: 1`; тіло не відповідає `reorderRequest` або називає рядок двічі за `String(key)`, тіло `{message}`, не 422) · 404 (таблиця без `sortableRows`) · 404 (ключ поза scope) · 403 · 204 |
| Async options фільтра | `GET {endpoint}/options/{filter}?search=&limit=&cursor=&values…` (`options.schema.json#/$defs/request`, Q6, D42) | `{items:[{value,label,depth?}], hasMore, cursor?}` |

Цільові URL `{endpoint}/…` клієнт будує конкатенацією (D25 у `docs/decisions.md`): рівно `endpoint + "/" + suffix`, де фіксований суфікс (`selection`, `reorder`, `reveal`) додається як є, а параметр шляху — одним сегментом `encodeURIComponent(String(param))` після фіксованого префікса (`actions/{key}`, `actions/runs/{runId}`, `buttons/{key}`, `options/{name}`). `endpoint` ніколи не закінчується на `/` і ніколи не дорівнює `/`; клієнт вставляє рівно один `/` і ніколи не прибирає, не додає й не нормалізує слеші; обчислений URL MUST відповідати `common.schema.json#/$defs/localHref`.

Відповідь на рядкову й глобальну action-кнопку залежить від клієнта (D40). Inertia-візит (лише таблиця сторінки): успіх — `303 See Other` на сторінку таблиці (або на `redirect` обробника, якщо це `localHref`), тости — у `xk.notify` наступного візиту; відмова, яку користувач має прочитати (422 `rowKey` чи доменна відмова з повідомленням, 409, 429), — `303` на ту саму сторінку без `Retry-After`, повідомлення в `props.errors` під ОДНИМ ключем — `key` команди (може містити `-`); 403 і 404 зберігають статус і відповідають JSON `errorBody`, ніколи не HTML/Inertia-сторінкою помилки й без `Location`, рендерер показує їх як повідомлення про помилку. JSON-клієнт (`X-Xitekit: 1`): успіх — `200` з `buttonResponse` `{redirect?, notify?}` (або `204` без тіла, що рендерер читає як `{}`), відмови — 422 `validation-error` (`rowKey` або ключ команди), 403/404/409 `errorBody`, 429 з `Retry-After` і `errorBody`. Дії таблиць віджетів дашборду — ЗАВЖДИ plain-JSON виклики, ніколи не 303: дія не виводить зі сторінки дашборду; після відповіді рендерер застосовує `notify`, переходить за `redirect` або оновлює віджет (лінивий — повторним запитом свого `url` з поточним query, вбудований — повним Inertia-візитом сторінки дашборду, бо partial reload несе лише `data` і `errors`); дії різних віджетів можуть іти одночасно. Шлях `buttons/{key}` обслуговує рядкові й глобальні `action`-команди, bulk — `actions/{key}`. Ключі унікальні в межах кожного списку окремо, той самий `key` MAY бути і в рядку, і в тулбарі, і в bulk (D39). `POST {endpoint}/buttons/{key}` з `rowKey`: рядкова команда, якщо вона є, інакше `rowKey` ігнорується і виконується глобальна, якщо вона є, інакше 404. Без `rowKey`: глобальна, якщо вона є, інакше 422 з ключем `rowKey`, якщо є рядкова, інакше 404. `POST {endpoint}/actions/{key}` — завжди bulk (404, якщо такої немає). На Inertia-візиті таблиці сторінки рендерер SHOULD надіслати поточний URL сторінки таблиці (зі своїм query) у необов'язковому полі `return`; `Location` відповіді 303 (успіху й відмови) — цей `return`, якщо він є `localHref` і його шлях збігається зі шляхом сторінки таблиці, інакше — шлях сторінки без query. `return`, який не є `localHref` або веде на інший шлях, ігнорується, ніколи не супроводжується. Сервер MUST NOT читати `Referer` і MUST NOT брати попередній URL із сесії, щоб побудувати `Location`. Результат MUST бути `localHref`; `redirect` обробника, якщо він `localHref`, має перевагу над `return`. Рендерер бере стан фільтрів, сортування й сторінки з `meta` сторінки, на яку потрапив (D40).

Кілька таблиць на одній сторінці — лише як lazy-віджети дашборду чи сторінки запису; з `features.history` стан кожного віджета живе в URL сторінки під простором імен `{id}[` (`orders[filter][status]=paid&orders[page]=2`), голі ключі лишаються за таблицею сторінки (D72, розд. 8.26).

Query string — **Spatie-стиль** `filter[x]=…`, `sort=-id`, `page`, `perPage`, `search`, `search[field]=`, `strict`; legacy-формат `filter=a:1;b:2` **не підтримується** (розд. 8.1, 8.14). Булевий фільтр без `options` передається як `filter[x]=1` (так) або `filter[x]=0` (ні); із `options` — значення обраної опції (D32). Булевий фільтр має три стани: «будь-який» (порожній параметр; або параметра немає, якщо фільтр не має `default`, бо інакше застосовується `default`, D36), «так» (`1`), «ні» (`0`); `nullable: true` не додає значення на дроті, `0` ніколи не збігається з NULL, а вибір «не задано» сервер оголошує через `options` і `strategy: "custom"` (D35). Те саме для будь-якого типу фільтра (D61): `nullable` не додає значення й опції, за `exact`, `prefix`, `in` і `range` NULL не збігається з жодним застосованим значенням, «не задано» — оголошене значення зі `strategy: "custom"`.

## 4. Форма

```json
{
  "$v": 1,
  "kind": "form",
  "id": "admin.items.edit-form",
  "mode": "modal",
  "title": "Item",
  "endpoint": "/_xk/form/admin.items.edit-form",
  "model": {
    "key": 12,
    "label": "Alpha Widget",
    "updatedAt": "2026-11-02T08:11:00Z"
  },
  "can": {
    "save": true
  },
  "fields": [
    {"attrs": {}, "class": "", "dependsOn": [], "disabled": false, "help": "Shown in lists.", "label": "Name", "maxLength": 120, "name": "name", "placeholder": null, "prepend": null, "readonly": false, "required": true, "rules": ["required", "max:120"], "size": 6, "translatable": null, "type": "text", "visible": true},
    {"create": {"fill": {"name": "$q"}, "form": "admin.brands.modal-form"}, "edit": null, "label": "Brand", "limit": 20, "minInputLength": 0, "multiple": false, "name": "brand_id", "nullable": false, "required": true, "search": {"enabled": true, "fields": ["name"]}, "searchable": true, "selected": [{"label": "Acme", "value": 3}], "source": {"options": "brand_id"}, "tree": false, "type": "async_select"},
    {"currency": "UAH", "lazy": true, "min": "0.00", "name": "price", "precision": 2, "step": "0.01", "type": "money"},
    {"countries": ["UA", "US"], "country": "UA", "name": "phone", "type": "phone"}
  ],
  "modal": {
    "closeOnEscape": true,
    "confirmDirtyClose": true,
    "maxWidth": "2xl"
  },
  "rulesClient": {
    "name": ["required"]
  },
  "submit": {
    "label": "Save",
    "method": "put"
  },
  "values": {
    "brand_id": 3,
    "name": "Alpha Widget",
    "phone": {"country": "UA", "number": "+380501234567"},
    "price": {"amount": "12.50", "currency": "UAH"}
  }
}
```

### 4.1 Типи полів

| `type` | PHP | Ключі |
|---|---|---|
| `text` (`inputType`) | TextField, NumberField, PasswordField, HiddenField | `prepend`, `min`, `max`, `step`, `generator` (D81: `POST {endpoint}/generate/{name}`) |
| `textarea` | TextareaField | `rows` |
| `boolean` | BooleanField | — |
| `select` | SelectField, MultiSelectField | `options[]`, `multiple`, `searchable`, `nullable` |
| `async_select` | WireSelect, WireMultiSelect, NestedSetSelect, BelongsToManyField | `multiple`, `tree`, `source`, `create`, `edit`, `selected` |
| `datetime` | DateTimeField | `time`, `format`, `timeFormat`, `mode`, `allowClear` |
| `time` | TimeField | `allowClear` |
| `money` | MoneyField | `currency`, `precision`, `min`, `max`, `step`, `lazy`; значення `{amount, currency}` (8.13) |
| `phone` | PhoneField | `country`; значення `{number, country}` (8.13) |
| `checkbox` | CheckboxField (нове) | `options[]`, `multiple` (8.12) |
| `radio` | RadioField (нове) | `options[]`, `inline` (8.12) |
| `rich_text` | RichTextField | `toolbar`, `minHeight` |
| `markdown` | ToastUiField | `initialEditType`, `previewStyle`, `height`, `toolbarItems`, … |
| `key_value` | KeyValueField | плейсхолдери і підписи |
| `file` | FileUploadField | `multiple`, `accept`, `maxSize`, `maxFiles`, `existing` (media); значення — `null` / `{id}` / `{token}`, з `multiple` — список (D69) |
| `media_gallery` | MediaGalleryField | `collection`, `sortable`, `maxFiles`, `existing`; значення — список `{id}` / `{token}` у порядку користувача; upload через `endpoint` форми (D69) |
| `tags` | TagsField | `suggestions`, `allowCreate`, `maxItems` (D60) |
| `text_list` | TextListField | `addLabel`, `maxItems` (D60) |
| `component` | CustomLivewireField → CustomVueField | `component`, `props` |
| `group` | немає | `fields[]` — дочірні поля дозволених типів, вкладеність до 3 рівнів; значення — об'єкт за іменами дочірніх полів, помилки `group.child` (D121) |
| `repeater` | немає | `fields[]`, `min`, `max`, `sortable`, `addLabel`; значення — список рядків (D122) |

Кроки майстра — ключ форми `steps`, не тип поля (D123). Повний перелік ключів — `field.schema.json`; колонка PHP — лише карта міграції.

`translatable: ["uk","en"]` → значення `{uk: "...", en: "..."}`, помилки `name.uk`; для `tags`, `text_list`, `select`, `radio`, `checkbox` і `key_value` кожна локаль тримає значення самого типу (D71).

## 5. Протокол форми

| Подія | Запит | Відповідь |
|---|---|---|
| Відкрити модалку | `GET {endpoint}?key=12&fill[x]=…` (JSON, не Inertia-візит); дочірня форма — ще й заголовок `X-Xitekit-Parent` (D73; ніколи не в query) | Form schema + values |
| Зміна поля з залежними (`dependsOn`, `isRequiredWhen`, `displayIf`, `options` від іншого поля) | `POST {endpoint}/resolve` `{values, changed:"brand_id", key?}` (`key` — `model.key` форми редагування, D94) (debounce 250 мс) | `{fields: [patch…], values: {patch}}`: лише змінені поля, з очищенням залежних |
| Live-валідація поля | `POST {endpoint}/validate` `{values, field, key?}` (`key` — `model.key` форми редагування, D70) | `{errors}` |
| Збереження | `POST {endpoint}` (create) / `PUT {endpoint}/{key}` `{values, updatedAt, version?, locked?}` (`version` — непрозорий токен блокування, що замінює `updatedAt`, коли модель його має, D67; нерозпізнаний `locked` — як невдале збереження, не 409; D66) | 200 `{status, message, model:{key,label}, redirect?}` · 422 `{errors}` · 409 `{conflict:true}` (version або updated_at, D67) · 429 `{message}` + `Retry-After` (JSON-клієнт сторінкової форми/пресету понад rate limit, D26) |
| Async options поля | `GET {endpoint}/options/{field}?search=&limit=&cursor=&key=&values…` (`options.schema.json#/$defs/request`, Q6, D42; `key` лише у формі редагування, D94) | `{items, hasMore, cursor?}` |
| Створити пов'язане (createNewModel) | відкрити дочірню форму `create`/`edit` поверх батьківської (стек модалок, до 3 рівнів) з `fill` і `fillFrom` (поточні значення полів батька); `formRef.parent` іде в заголовку `X-Xitekit-Parent` на всі виклики дочірньої форми (D73) | save дочірньої форми — `model:{key,label}`; `key` стає значенням поля батька (`multiple` — додається), далі resolve залежних; збереження батька перевіряє значення знову |
| Upload | `POST {endpoint}/upload/{field}` (multipart, одна частина `file`, один файл на запит) | 201 `{token, name?, mime?, size?}` (`upload.schema.json`) · 422 `{errors}` під `<name>` · 400 · 401 · 403 · 404 · 413 · 419 · 429; значення поля — `{id}` (збережене media з `existing`) або `{token}` (новий upload): одне для `file` без `multiple`, список у порядку користувача для `multiple` і `media_gallery`; при save токени переводяться в media, відсутні id відкріплюються (D69) |
| Dirty close / leave | клієнт порівнює `values` з початковими (плюс незбережені upload) → confirm `ui.state.unsaved_changes` з `ui.action.stay`/`ui.action.leave`: модалка — `modal.confirmDirtyClose`, сторінка — `page.confirmDirtyLeave` (за замовчуванням `true`, `auth.*` — ніколи; D73) | |

Ціль оновлення — рівно `endpoint + "/" + encodeURIComponent(String(model.key))`; так само `resolve`, `validate`, `options/{name}`, `upload/{name}`: рівно один вставлений `/`, без прибирання, додавання чи нормалізації слешів, а обчислений URL MUST відповідати `localHref` (D25 у `docs/decisions.md`; `check:schema` перевіряє ціль оновлення кожної форми з `model`).

Для `PageForm` той самий протокол. Сторінка Inertia отримує form schema як prop, а save іде через `router.post/put` (Inertia-форма з `errors` у props). Невдалий submit сторінкової форми через Inertia-візит відповідає `303 See Other` назад на сторінку форми, помилки приходять у `props.errors` наступного візиту, значення паролів не повертаються ніде; 422 лишається для модалок, drawer і JSON-клієнтів (D20 у `docs/decisions.md`). Усі redirect- і action-URL — same-origin (`localHref`, `endpoint`; там само). Кожен plain-JSON виклик під `/_xk/` (дані таблиці, options, selection, actions, reorder, reveal, завантаження/resolve/validate/JSON-збереження форми, lazy-віджет, палітра, notifications poll, uploads) несе заголовок `X-Xitekit: 1`, інакше сервер відповідає 400 до маршрутизації й перевірки доступу; Inertia-візити (`X-Inertia`) і URL сторінок — без змін (D24 у `docs/decisions.md`). `props.errors` сторінки має один рядок на ключ, тіло 422 — список (D23). Submit понад rate limit відповідає так само за типом клієнта: Inertia-візит — 303 назад на сторінку форми без `Retry-After`, повідомлення в `props.errors` під одним ключем (`email` для пресетів `auth.*`, інакше шлях поля на вибір сервера); JSON-клієнт — 429 з `Retry-After` у цілих секундах (округлення вгору, щонайменше 1) і тілом `{message}` (`common.schema.json#/$defs/errorBody`); паролі не повертаються в жодній із відповідей (D26, D27). Будь-який інший plain-JSON виклик під `/_xk/`, який сервер обмежує (lazy-віджет, options, дії, reorder, selection, reveal, перемикач локалі), отримує ту саму відповідь 429 з `Retry-After` і `{message}`; рендерер показує повідомлення як екранований текст у стані помилки цього виклику й не повторює його сам до `Retry-After`; зворотний відлік — MAY рендерера, ключів словника для нього немає (D50). Помилку, ключ якої не відповідає жодному показаному полю, рендерер MUST показати в загальному алерті форми; окремого ключа рівня форми немає (D27). Імена інпутів однієї форми MUST бути унікальні; поле з `confirmation: true` займає ще й `<name>_confirmation` (D28); форму з повторюваними іменами рендерер не рендерить (fail closed: помилка некоректного payload, жодного інпута, нічого, що може відправити форму; D51). Кожен Inertia-візит `GET` надсилає `X-Inertia-Version`; якщо версія не збігається, сервер відповідає 409 з `X-Inertia-Location`, а клієнт робить повне завантаження сторінки (D30). Inertia-клієнт не надсилає заголовок, коли версія порожня (`""`), тож бекенд без версіонованої збірки MUST вважати відсутній заголовок збігом, а бекенд із версіонованою збіркою відповідає 409 і на відсутній заголовок (D53). Сервер SHOULD віддавати `errors` (`{}`, коли помилок немає) у кожній Inertia-відповіді, partial reload теж; рендерер MUST NOT вважати відсутні `errors` у partial reload «без змін» для області помилок таблиці (D33) і вирішує за сирою відповіддю до злиття Inertia (interceptor відповіді візиту або рівноцінний механізм): відсутні `errors` — це `{}`, повторно надісланий набір, навіть незмінний, показується як новий (D53). `errors` завжди пласкі: іменовані набори помилок Inertia не використовуються, рендерер не надсилає `X-Inertia-Error-Bag`, сервер його ігнорує (D51).

## 6. Модалки, нотифікації, меню, i18n

- **Модальний стек** — клієнтський (`useModalStack()`): форма відкривається за `form id`, дані підтягуються через `GET`. Аналог `wirekit.modal` без серверного стану.
- **Нотифікації:**
  - flash `notify` у shared props Inertia (`xk.notify: [{type,message}]`);
  - toast у клієнті;
  - DB-нотифікації через `/_xk/notifications` (+ Reverb-подія `xk.notifications.changed` з `{}` (D82) або polling `poll_ms`).
- **Меню:** `shared.xk.menu`. Сервер віддає дерево вже з виконаними `canSee` і `canSeeWhen`, з бейджами.
- **Command palette:** `GET /_xk/palette?q=&module=&cursor=` → `{modules:[{id,title,icon?,items:[{id,title,subtitle,icon,action:{url|event}}],cursor?}]}`; вмикається `xk.palette.search` (D79).
- **Idle session:** `GET /_xk/session` → `{remaining}` (не продовжує сесію), `POST /_xk/session` → `{remaining}` (продовжує, лише за кліком); вмикається `xk.session` (D244).
- **Password confirmation:** будь-який plain-JSON виклик може відповісти `423` з `X-Xitekit-Confirm: password` до виконання дії (Inertia-візит — `303` на сторінку підтвердження); `POST /_xk/auth/confirm-password` `{password}` → `204` · `422` під `password` · `429` · `401` · `419`, після `204` рендерер повторює виклик один раз; сторінка підтвердження — пресет `auth.confirm`; діалог вмикає `xk.passwordConfirmation` (D253).
- **i18n:** `shared.xk.i18n` — словники `xitekit::table.*`, `xitekit::form.*` для поточної локалі. Locale switch = `POST /_xk/locale` + full reload.

## 6a. Доступ і чутливість у контракті (сервер вирішує, клієнт лише показує)

Вихідні правила (обов'язкові для PHP і Rust, перевіряються фікстурами):

1. **Row scoping невидимий для клієнта.** Схема й `meta` не містять умов скоупу. Запит клієнта не може його зняти чи змінити. `meta.total` рахується вже в скоупі.
2. **Невидима колонка/поле відсутні в схемі, у `rows`, у `sort.allowed`, у `filters`, у `search`.** Це не `hidden: true`, а повна відсутність. Сервер не вибирає її з БД, якщо від неї не залежить дозволена обчислювана колонка.
3. **Замаскована колонка** лишається в схемі з `masked: true` і `mask` (`phone`, `full` або `partial`, D113). У `rows` приходить **вже замаскований** рядок (сирого значення в JSON нема). Для неї `sortable`/`filterable`/`searchable` = `false` (інакше можна відновити значення сортуванням і фільтрами).
4. **Обчислювана колонка**, що залежить від чутливого поля, або явно оголошує `dependsOnSensitive: ["phone"]` і успадковує його маску, або має власне право. Інакше це витік; перевіряється в тесті.
5. **Reveal:** `POST {endpoint}/reveal` `{key, column}` → `{value}` лише при наявності права `revealable`; кожен виклик пишеться в аудит на сервері. Клієнт ніколи не отримує сиру чутливу величину інакше.
6. **Форми:** поле без права `canSee` відсутнє; з правом лише на перегляд — `readonly: true`; замасковане поле приходить у `values` маскою, а надіслане клієнтом значення для нього **ігнорується** (не перезаписує). Усе, чого немає в схемі, ігнорується при `fill` (allowlist).
7. **Дії:** `can.*` у схемі — лише підказка UI. Сервер повторно перевіряє policy і скоуп на кожен виклик, у тому числі для вибору «усі сторінки» (`selection.all`).

```jsonc
{ "type": "text", "name": "phone", "title": "Телефон",
  "sortable": false, "filterable": false, "masked": true, "mask": { "kind": "phone", "keep": 4 },
  "revealable": true }
// rows[0].cells.phone = { "masked": true, "v": "•••• •• 4821" }   (сирого значення в JSON немає)
```

## 7. Conformance-набір

> Нормативний опис — `docs/fixtures.md` і `docs/case-dsl.md` (схеми `case*.schema.json`); тут лише огляд.

Один набір на всі бекенди. Фікстура = детермінований сценарій: **seed + актори (права) + кроки запиту → очікувані відповіді**.

```
fixtures/<group>/<case>/
  case.json                       # id, kind, subject, actors, since, contract (номери розділів цього файлу), leaks
  input.json                      # мова-нейтральний DSL: таблиця/форма, колонки, фільтри, scope, mask (case-input.schema.json)
  seed.sql                        # мінімальний датасет
  actor.json                      # актори та їхні права (case-actors.schema.json)
  request.json                    # кроки запиту (case-request.schema.json)
  expected.<actor>.protocol.json  # відповідь на кожен крок (case-protocol.schema.json)
  expected.<actor>.schema.json    # очікувана схема (за потреби)
  expected.<actor>.rows.json      # очікувані рядки (за потреби)
```

Обов'язкові кейси `fixtures/access/` — список `REQUIRED_ACCESS_CASES` у `scripts/check-cases.mjs` (перелічено в `docs/fixtures.md`); `check:cases` падає, якщо якогось бракує.

Порядок перевірки:
- Rust (`xitekit-rs`, `cargo test`) будує таблицю/форму з DSL і звіряє відповіді по **кожному актору**; **побайтово однаковий канонічний JSON** (`docs/canonical-json.md`) — вимога приймання.
- PHP (`xitekit-php`, Pest) проганяє ті самі фікстури, коли приєднається (1.x, поза гейтом 1.0, XIT-241).
- Vue (Vitest) рендерить фікстури без бекенду.
- CI spec запускається лише вручну (`docs/ci.md`); перевірки локально — `npm run check:all`.

## 8. Доповнення v1.1 (рішення Олександра 04.12.2026; закривають прогалини з `analysis/*.md`)

### 8.1 URL-контракт таблиці
`GET ?page=2&perPage=25&sort=-created_at,name&search=audi&search[sku]=AB-12&strict=1&filter[status]=active&filter[created_at][from]=2026-01-01&filter[created_at][to]=2026-01-31&filter[tag][]=1&filter[tag][]=2`.
Стан фільтра типізований: `scalar | list | range`. Значення валідуються за типом фільтра: некоректна дата/число → `422 {errors:{"filter.created_at":…}}` для plain-JSON клієнта, не 500. Клієнта сервер визначає лише за заголовками, у такому порядку: `X-Inertia: true` — Inertia-візит; інакше `X-Xitekit: 1` — plain-JSON клієнт (D24); інакше — документний запит (навігація браузера, закладка) (D48). Inertia-візит (повний чи partial reload) або документний запит сторінки таблиці ніколи не отримує 422 за некоректний параметр запиту: сервер віддає сторінку (`200`), відкидає некоректний фільтр (як порожній; його `default` не повертається), кладе повідомлення в `props.errors` під ключами Q7 (`filter.x`, `filter.x.from`, `filter.x.to`) лише для цієї відповіді, без redirect; `meta.filters` показує фактичний стан. Загальне правило: Inertia-запит ніколи не отримує не-Inertia 4xx JSON за помилку, яку користувач може виправити: `GET` — сторінка з `props.errors`, `POST`/`PUT`/`PATCH`/`DELETE` — `303` назад із `props.errors`; 403/404 зберігають статус і `errorBody` (D48). Некоректне значення ніколи не потрапляє в `meta.ignored` (D41). Значення текстового фільтра, межі текстового діапазону чи `async_select` з керівним символом (U+0000–U+001F, U+007F–U+009F) — 422 з ключем фільтра; значення `async_select` довше за 255 символів — 422; пошуковий термін (`search`, `search[key]`, `search` запиту options) ніколи не дає 422: кожен керівний символ замінюється пробілом, термін обрізається, сервер SHOULD обмежити довжину (рекомендовано 255) (D41). Імена фільтрів однієї таблиці MUST бути унікальні (D41). `filter[k]`, де `k` — поле сортування чи фільтра видимої незамаскованої колонки, а фільтра `k` для актора немає, ігнорується з `not_allowed`; причини перевіряються в порядку Q13: `k`, що не називає нічого видимого, — `unknown`, `k` замаскованої колонки — `masked`, і лише потім `not_allowed` (D41). `perPage`, якого таблиця не пропонує (не з `perPageOptions` і не її `perPage`, або не додатне ціле), — ніколи не 422: сервер бере `perPage` таблиці й MUST записати `{param: "perPage", value, reason: "not_allowed"}` у `meta.ignored`; без `perPageOptions` або з вимкненою пагінацією віджета — будь-який `perPage` (і власний розмір таблиці) `disabled`, тож рендерер SHOULD NOT надсилати `perPage` таблиці без `perPageOptions` (D42). Булевий фільтр без `options` приймає лише `filter[x]=1` і `filter[x]=0`; будь-яке інше значення — така сама 422 з ключем `filter.x` (S9, D32). Параметр фільтра, усі значення якого порожні (порожній рядок або лише пробіли: значення, обидві межі діапазону, кожен елемент списку), означає «без значення»: нічого не застосовується, нічого не потрапляє в `meta.ignored`, 422 немає; текстові значення обрізаються від Unicode White_Space (той самий набір, що для перевірки на порожнечу й пошукових термінів, N3, `search.schema.json`; не лише ASCII: `filter[name]=%C2%A0Alpha` — `Alpha`), інші читаються як надіслані (`filter[qty]=%205` — 422); діапазон з однією межею — напіввідкритий. Порядок: (1) перевірка на порожнечу значення як надіслано, (2) обрізання тексту від Unicode White_Space, (3) перевірка типу й керівних символів (D41), тож `filter[name]=%09` порожній, `filter[name]=%09Alpha` — `Alpha`, а `filter[name]=Al%09pha` — 422. Порожній параметр будь-якої форми, навіть форми, якої фільтр не приймає (`filter[flag][]=` на скалярному булевому фільтрі), — «без значення», не 422; рендерер надсилає порожню форму, що відповідає `state` фільтра (`filter[x]=`, `filter[x][]=`, `filter[x][from]=&filter[x][to]=`); на лінивому віджеті з вимкненими `filters` кожен `filter[...]` — `disabled` (D37). `default` фільтра сервер перевіряє, коли будує схему (невалідний `default` — помилка конфігурації сервера, не 422), і застосовує, коли в запиті немає жодного параметра `filter[x]`; `meta.filters` його показує; `filter[x]=` знімає його, тож рендерер, очищаючи фільтр із `default` (його контрол показано: таблиця сторінки або віджет з увімкненими `features.filters`), MUST надіслати порожню форму (D36) і надсилати її в кожному наступному запиті таблиці (сортування, сторінка, пошук, інші фільтри), доки користувач не задасть значення чи не скине фільтри: фільтр із `default`, якого немає в `meta.filters`, очищений (або відкинутий, D48), інакше наступний запит знову застосує `default`. Невідомий ключ `filter[...]`/`sort`/`search[...]` (поза allowlist видимих і не замаскованих колонок / `SearchSpec`) → ігнорується з записом у `meta.ignored`. Legacy `a:1;b:2` не підтримується; конвертер для старих закладок — поза ядром.
Параметри пошуку: `search=` (глобальний рядок), `search[field]=` (AND, лише allowlist `SearchSpec`), `strict=1` (режим strict). Порожній `search` — без обмеження. Семантика — розд. 8.14.

### 8.2 Комірки без HTML
Рядок завжди екранується клієнтом. Довільна розмітка — лише тип `component`: `{ "type": "component", "component": "OrderStatusCell", "props": {…JSON…} }`; компонент зареєстрований у Vue (`registerColumn`), props — тільки JSON. Тип `html` **вилучено**. Поля `description`/`help` форм — plain text або обмежений inline-набір (`b`, `i`, `a[href]`), серверно санітизований.

### 8.3 Вимоги безпеки (P0 із `analysis/wiretables.md` §5.1, обов'язкові для всіх бекендів)
1. **Locked state:** вибір рядків, діючий action і параметри дії зберігаються на сервері, клієнт отримує лише непрозорий дескриптор; клієнтські значення не довіряються (S2, S6, S7). Scope вибору — id таблиці + актор, **не** `Referer`. Токен `lockedState` (D66) видає лише бекенд, що володіє таблицею чи формою; це дескриптор (≥128 біт CSPRNG або посилання з MAC під ключем сервера, без читабельних ідентифікаторів), а не сам стан. Два призначення: стан таблиці (вибір і запуск дії на ньому) і заблоковані значення форми. Токен прив'язаний до актора й сесії входу (секрет, що змінюється при кожній зміні актора: вхід, вихід, імперсонація, зміна пароля), таблиці/форми, призначення, а для форми — і до запису (`model.key` або create). Клієнт повертає останній отриманий токен без змін, не зберігає його поза об'єктом сторінки Inertia і після відмови не повторює запит без токена. Ротація: старий токен SHOULD діяти пільговий час; кожен живий токен веде до поточного стану; `expiresAt` — лише підказка. Токен не є обліковими даними: сесія, CSRF, ability і scope перевіряються раніше, а токен — до валідації значень, до порівняння `updatedAt` і до побічних ефектів. Без токена — збережений стан, як і раніше. Нерозпізнаний токен — однакова для всіх випадків відмова: запуск дії — 422 під ключем команди; збереження форми — як невдале збереження (303 D20 або 422, ключ за D27), не 409; модалка лишається відкритою й пропонує перезавантажити форму.
2. **Авторизація на кожну дію й сорт:** `ability` перевіряється сервером **для кожного рядка** (S3); `reorder`/`moveUp/moveDown` — policy на модель + scope (S4); формат запиту — `reorderRequest` (D34), порядок перевірок і відповідь 400 на некоректне тіло — D52. Таблиця без явного `authorize`/`scope` не реєструється (S8).
3. **Видимість per user:** кеші умов (`displayIf`) ключуються актором; статичних кешів без користувача немає (S5). Totals пагінації кешуються за `state + scope + actor`, не віддаються клієнту.
4. Невалідні значення фільтрів → 422 для plain-JSON клієнта (S9); Inertia-візит отримує сторінку з `props.errors` (D48); комірки/описи без сирого HTML (S1).
Кожен пункт має фікстуру в `fixtures/access/` (зокрема `scoping`, `column-hidden`, `masked-sort-blocked`, `reveal-audit`, `form-readonly`, `fill-ignores-masked`, `hidden-not-saved`, `locked-selection`, `action-per-row-policy`, `table-query-rules` для D36–D42 і D48, `rate-limited-submit` для D26 і D47, `reorder-invalid` для D52); повний список обов'язкових кейсів — розд. 7.

### 8.4 Елемент меню (`shared.xk.menu`)
```jsonc
{ "type": "item|group|divider", "id": "cars.brands", "title": "Бренди", "icon": "i-heroicons-tag",
  "href": "/admin/brands", "external": false, "method": "get", "target": null,
  "badge": { "text": "3", "color": "primary" }, "active": true, "collapsed": false, "children": [] }
```
Сервер виконує `canSee`/`canSeeWhen`/`badge`; `href` може бути URL або іменований маршрут, вирішений на сервері; без `external: true` — лише `localHref`, з ним — будь-яке посилання для показу, і тоді `method` лише `get` (D68); відхилена видимість = елемента немає.

### 8.5 Layouts (`shared.xk.layout`)
`{ "kind": "app|guest|auth", "showLocaleSwitcher": true, "showNotifications": true, "showThemeToggle": true, "collapsibleSidebar": false, "brand": {…}, "topbar": [{"id","icon","badge","action"}] }` + сторінкові `breadcrumbs: [{title, href?}]` і явний `back: {href}|null` (авто-back вилучено); `href` у них і `brand.href` — `localHref` (D68). Слоти — іменовані зони: `brand`, `sidebar`, `headerLeft`, `topbar`, `breadcrumbs`, `actions`, `footer`.
Без `shared.xk.layout` сторінка з пресетом `auth.*` рендериться в `auth` (D18), а будь-яка інша — у `guest`; `app` не виводиться з `user`, `menu` чи типу сторінки (D65). Сервер МУСИТЬ надіслати `kind: "app"` там, де потрібна оболонка застосунку, і SHOULD надсилати `layout` на кожній іншій сторінці. Правило береться з `xk` останнього повного візиту: partial reload без `xk` layout не змінює. `layout` без `kind` або з невідомим `kind` невалідний; рендерер трактує його як відсутній (ніколи не `app`).

Метадані документа — `shared.xk.head` (D125): `{ "title", "appName", "titleTemplate": "{title} · {app}", "description", "themeColor": "#7c3aed" | {"light","dark"}, "robots": "noindex|index" }`. Без `head` рендерер не керує тегами; при повному переході на таку сторінку він прибирає свої теги `data-xk-head` і відновлює заголовок за замовчуванням (`data-xk-default`). Сервер рендерить заголовок і теги (`data-xk-head`) у початковий HTML, рендерер оновлює їх після кожного повного переходу (часткові перезавантаження нічого не змінюють). `index` (і Open Graph) лише на публічних сторінках `guest`; на `app` і `auth` завжди `noindex`.

### 8.6 Auth і профіль
Сторінки — звичайні `kind:"form"`, `mode:"page"` **без моделі** (поля — ті самі примітиви). Пресети `kind: "auth.login|auth.register|auth.forgot|auth.reset|auth.verify|auth.twofactor|auth.browser|profile.edit|profile.password|profile.twofactor|profile.social|profile.mcp|profile.sessions|auth.consent"` задають набір полів, заголовки й кнопки; сервер може доповнити/замінити поля. Ендпоінти `/_xk/auth/*` віддають стандартні відповіді 422/redirect: Inertia-візит — основний протокол (303 назад на сторінку форми), JSON-клієнт із `X-Xitekit: 1` отримує 422 (D20, D22, D24 у `docs/decisions.md`). Посилання `links` пресетів — `navHref` (D21). Submit понад rate limit: Inertia — 303 з повідомленням під `email` для `auth.*` (для `profile.*` — шлях поля на вибір сервера, SHOULD — поле, яке користувач відправляв, `current_password` для `profile.password`, D50), JSON-клієнт — 429 з `Retry-After` і `{message}` (D26, D27); збереження введеного email у `values` після такого 303 — SHOULD (D50). Чекбокс `remember` в `auth.login` необов'язковий (D31). Поле, яке сервер додає до пресету і для якого немає ні рядка `ui.password.*`, ні ключа `auth.field.<name>` (таблиця «Field labels» у `docs/dashboard.md`), MUST мати непорожній `label` (`label` лише з пробілів не рахується) або рядок `auth.field.<name>`, який сервер сам надсилає в `xk.i18n`; без нього рендерер показує ім'я поля, «олюднене» без правил локалі (D29, D51). Ключ нижче імені вбудованого поля (`username.0`) рендерер показує біля поля або в загальному алерті, але ніколи не відкидає (D51). Правила: `password` без trim; `confirmation` і `current_password` — опції поля; `autocomplete` явний. Двофакторна автентифікація (TOTP + коди відновлення, D76): після правильного пароля лише челендж `auth.twofactor` у гостьовій сесії (до 15 хв, до 5 спроб, тротл на актора, код не приймається двічі); налаштування: пресет `profile.twofactor` з `twoFactor {status, actions, recoveryCodesLeft?}` і plain-JSON діями `enable`, `confirm`, `recovery-codes`, `disable` (відповіді `twoFactorResponse`, `no-store`, секрет і коди показуються один раз, QR малює рендерер локально). Зберігання секретів і політика (кому обов'язково) належать застосунку. Вхід через зовнішнього провайдера (Google, Telegram, D215): `providers` на `auth.login` (кнопки з `localHref` на власний старт-endpoint застосунку), серверний запис потоку, одна відмова на всі причини і той самий крок 2FA, що й після пароля; прив'язка й відв'язка лише з пресету `profile.social` після повторної автентифікації (відповіді `socialResponse`). MCP-сервер застосунку з OAuth 2.1 для AI-агентів (D241–D243): пресет `auth.consent` (сторінка згоди; OAuth-запит зберігається на сервері, у props лише його id; рішення — plain-JSON виклик з відповіддю `consentResponse {redirect}`) і пресет `profile.mcp` (персональні токени й підключені агенти на рівнях read/write/full, секрет показується один раз у `mcpResponse`); профіль безпеки — `docs/security.md` §10. Активні входи актора (D254): пресет `profile.sessions` зі станом `sessions {reauth, items, more?, accessHref?, actions}` і діями `{id}/end` та `end-others` (відповідь `sessionsResponse`), завжди з повторною автентифікацією; id сесії та рядок user agent не передаються ніколи. Модуль auth бекенду підключається до auth фреймворку (`laravel-rust`: один session guard на тип користувача, ролі — policies).

### 8.7 Drawer
`modal.mode: "modal|slideover"` + `modal.side: "right|left"`; ключі модалки: `maxWidth`, `closeOnEscape`, `closeOnClickAway`, `destroyOnClose`, `skipPrevious`, `confirmDirtyClose`. Окремого `kind:"drawer"` немає.

### 8.8 Diff (audit/print)
`{ "kind": "diff", "properties": {…new}, "old": {…}, "labels": {"field":"Назва"}, "resolvers": {"brand_id": {"label":"Бренд"}} }` — сервер вирішує зв'язки й маски; клієнт показує old → new без HTML.

### 8.9 Notifications API
`GET /_xk/notifications?page=` → `{items:[{id,title,message,url,read,createdAt}], unreadCount, hasMore?, menuBadges?}` (`page` — десяткове число від 1 без нулів попереду; сторінка розміру сервера, новіші першими; сторінка за кінцем порожня; інше значення `page` — голий `400`, D156); `POST /_xk/notifications/{id}/read`; `POST /_xk/notifications/read-all`; поллінг `pollMs` або Reverb. Відповідь може нести `menuBadges` `{id пункту меню: badge | null}` — живі бейджі меню без окремого таймера (лише там, де показуються нотифікації; подія каналу — повторний запит сторінки 1), лише в скоупі актора (D75). Toast: `shared.xk.notify[] = {id, type, message, description?, timeout?}` (id від сервера, `timeout` з даних).

### 8.10 i18n
`shared.xk.i18n` має простори `ui.*` (≈ 80 ключів: кнопки, стани, a11y, пагінація, password/phone), `table.*`, `form.*`, `auth.*`. Локалі: en, uk (D129; інші додаватимуться пізніше). Словники — з `xitekit-spec/i18n/*.json` (спільне джерело, не копіюється вручну в бекенди).

### 8.11 Locale
`POST /_xk/locale {locale}` → `204` + cookie/session; **middleware в ядрі кожного бекенду** застосовує збережену локаль до кожного запиту (не залежить від змонтованого switcher). `shared.xk.locales = [{code,label}]`, `shared.xk.locale`.

### 8.12 Поля `checkbox`, `radio`
`checkbox` — `{type:"checkbox", options?:[{value,label}], multiple?}` (одиночний = `boolean` variant `checkbox`); `radio` — `{type:"radio", options:[{value,label,disabled?}], inline?}`. `text.inputType` ∈ `text|email|url|tel|number|password|hidden|search`.

### 8.13 Phone і Money (wire-форми; **D3 прийнято 04.12.2026**)
- **Phone:** `{ "number": "+380501234567", "country": "UA" }` — `number` E.164, `country` ISO 3166-1 alpha-2 — регіон **самого номера**: виводиться з номера (метадані libphonenumber), а не з того, де номер ввели. `+1 202 555 0143`, введений у формі з регіоном UA, дає `US`.
  - Регіон за замовчуванням для вводу без `+` — опція поля `field.phone.country` (`050 123 4567` + `UA` → `+380501234567`). У значення вона не копіюється.
  - Негеографічні номери (коди +800, +808, +870, +878, +881, +882, +883, +888, +979) регіону не мають: поле приймає їх лише з `nonGeographic: true`, значення `{number, country: null}`; на формах `auth.*` і `profile.*` вони заборонені (D114).
- **Money:** `{ "amount": "12.50", "currency": "UAH" }`.
  - `amount` — **десятковий рядок** у основних одиницях (не число, не мінорні цілі): без втрат у JS/JSON, однаково для PHP/Rust/TS.
  - `currency` — ISO 4217, три великі літери, завжди присутній (навіть якщо UI ховає символ).
  - **Канонічний масштаб:** кількість знаків дорівнює exponent’у валюти (`"12.50"` для UAH, `"1200"` для JPY); більший масштаб дозволений лише якщо колонка/поле задає `precision`.
  - **Зберігання в БД** (decimal, мінорні цілі тощо) — деталь пакета/хоста, не контракт.
  - **Відображення:** поле `formatted` (готовий рядок, напр. `"12,50 ₴"`). Клієнт може переформатувати з `{amount,currency}` через `Intl`, але сервер завжди віддає `formatted`.
  - Округлення за замовчуванням — `HALF_EVEN` (банківське) при діленні/конвертації та `HALF_UP` для відображення; правила й крайні випадки — у фікстурах `fixtures/money/*`.
  - Реалізації: PHP — `brick/money`; Rust — `rust_decimal` + тонкий `Money`. **Окремого money-пакета немає**; колонка й поле `money` — звичайні примітиви.
  - Комірка: `{ "v": { "amount": "12.50", "currency": "UAH" }, "format": "money", "formatted": "12,50 ₴" }`.
  - Адаптер для `xitedev/money` (мінорні цілі) — поза ядром.

### 8.14 Пошук: `SqlSearchDriver` (D13 прийнято 04.12.2026)

Вбудований драйвер v1 — **звичайний SQL** (LIKE/ILIKE, `EXISTS`/`has_where`, за бажанням FULLTEXT). Семантика взята з `xitedev/deepsearch` (коміт `cdf563a`): пошук по полях, по оголошених залежностях, режими hybrid/exact/strict. Окремий пакет і Meilisearch/Typesense у v1 не потрібні. Інтерфейс `SearchDriver` лишається, щоб зовнішній рушій можна було підключити пізніше (typo-tolerance, дуже великі таблиці).

**URL** (доповнює 8.1):
- `search=` — глобальний рядок по всіх `SearchSpec.fields` і `relations`.
- `search[field]=` — лише ключі з allowlist; той самий пайплайн, що й глобальний, але лише це поле/шлях; кілька ключів і `search=` з'єднуються **AND**. Невідомий ключ → `meta.ignored`.
- `strict=1` — режим `strict`. Без параметра діє `SearchSpec.mode` (дефолт `hybrid`).
- Порожній / відсутній пошук — обмеження не додається (лишаються фільтри).

**Режими.** `hybrid`: кожне слово (пробіл) має десь знайтись (AND між токенами, OR між полями/relations); поля з `exact[]` додатково порівнюються через `=`. `exact`: `=` по всіх полях, без partial. `strict`: `LIKE` без автоматичних `%` лише по кореневих `fields` (relations і `keyExact` не беруть участі; викликач сам ставить вайлдкарди).

**Інші правила hybrid:** опційно `splitByComma` (дефолт false) — кома = OR-фрагменти; `keyExact` (дефолт false) — числовий фрагмент також шукає `id = n`; `normalize.digits` / `alnum_upper` застосовується і до терміну, і до колонки (SQL `REGEXP_REPLACE`), бо сама нормалізація запиту не влучає в збережене `012-3456`; `strategy` per field: `like` (дефолт), `prefix`, `full_text` (mysql/mariadb/pgsql; sqlite → like). Регістр: `LOWER(CAST(col AS text))` — індекс btree на колонку не використовується (навмисно). Сортування результатів — `sort=` таблиці, не релевантність.

**`SearchSpec`** (таблиця / async-select): `{ enabled, mode, strictToggle, placeholder, fields[], exact[], relations:[{path,fields[]}], keyExact, splitByComma, minLength, normalize, strategy }`. Замасковані поля не входять. Драйвер **не обходить scope і маски** (ядро застосовує scope до того самого SELECT; шлях `keys()` + `id IN` заборонений).

**Фікстури** `fixtures/search/*`: корпус + `{url, spec, expected_ids}` як множина. Кейси: одне слово; токени на різних полях/relations; `search[name]=`; `search=` AND `search[sku]=`; `strict=1`; exact; `keyExact` + кома; нормалізатори phone/sku; кирилиця; порожній пошук; невідомий `search[nope]`. Options-ендпоїнт: `GET …/options?search=&limit=&cursor=`. Він поблажливий і обмежений, ніколи не відповідає 422 на власні параметри: некоректний `limit` — 20, понад 100 — 100; задовгий (>512), зіпсований чи з керівним символом `cursor` — перша сторінка; `search` очищується, обрізається й скорочується до 255 символів (D42).

### 8.15 Поле як примітив і форма без моделі
`FieldSpec { type, name, label, help, placeholder, required, disabled, readonly, visible, size, attrs, rules, dependsOn, can, sensitive, mask }` + codec `encode/decode`. Форма: `{ kind:"form", fields[], values, submit, model? }` — `model` необов'язковий. `visible:false` (результат `displayIf`) → поле не валідується й не зберігається (`hidden-not-saved`); `disabled` залежного поля лише за явним `disableUntilDependenciesSet:true`; `password` значення не обрізається. Усі значення складних типів — структурований JSON.

### 8.16 Reveal (v1)
`POST {endpoint}/reveal {key, column}` → `{value}` лише з правом `revealable`; кожен виклик аудитується сервером (актор, ресурс, колонка, час); маска й audit — у фікстурі `reveal-audit`.

### 8.17 Версіонування spec
Semver: patch — виправлення схем/фікстур без зміни поведінки; minor — нові типи/ключі зі зворотною сумісністю; major — breaking (після 1.0.0). **Для лінії 0.x джерело правди — [`docs/versioning.md`](versioning.md):** breaking це minor bump плюс позначка в `CHANGELOG.md`, не major. Кожен PR зі зміною контракту оновлює `CHANGELOG.md` spec. Ворота G2: 4 тижні без breaking у spec.

### 8.18 Сторінка запису і значення stat (0.4.0-alpha.0)

`kind: "detail"` — сторінка одного запису лише для читання (D54, `docs/detail.md`, `schema/detail.schema.json`): компонент `Xitekit`, props `schema`, `xk`, `errors`, без `data`. Значення згруповані в секції (`{id, title?, columns?, items}`, без вкладення), кожне значення — комірка таблиці (`table-data.schema.json#/$defs/cell`): приховане відсутнє, масковане — замаскована комірка, reveal — `POST {endpoint}/reveal` з `{key: model.key, column: name}`. `endpoint` сторінки називає запис; команди — `scope: "global"` (`link`, `modal`, `action`), `action` йде на `endpoint + "/buttons/" + key` з `globalButtonRequest` і отримує відповіді D40 (Inertia-візит — 303 назад на сторінку запису). Редагування — лише через форму. Пов'язані списки й цифри — віджети дашборду. З D77 сторінка може замість `sections` + `widgets` нести `blocks`: типізовані блоки `fields`, `stat`, `table`, `media`, `activity`, `component` на сітці зі `span` (і `chart`, D78: десять типів графіків, дані лише значеннями, ліниве завантаження і live-оновлення `refreshMs`, див. `docs/dashboard.md`), а також `status` (бейдж) і `meta` (до 6 ключових фактів) під заголовком; невидимий блок відсутній, порожній пропускається. Запис поза скоупом — 404.

Stat дашборду може мати `valueType` (`text`, `date`, `datetime`, `badge`, `link`; D55): без нього — число чи гроші за D19, як і раніше; з ним — без `delta`, а `value` може бути `null` (картка показує `ui.dashboard.no_value`). Лінивий stat (D56) несе `url` замість `value`: `GET {url}` з `X-Xitekit: 1` повертає `{valueType?, value, delta?}` (`statWidgetResponse`), стани — skeleton, `forbidden`, `not_found`, `error` з повтором; один запит на візит сторінки плюс повтор лише на дію користувача, без поллінгу, крім stat з `refreshMs` (D110), що оновлюється як живий chart.

### 8.19 Ключі в безпечному діапазоні (0.5.0-alpha.0)

Цілий ключ (`common.schema.json#/$defs/key`: ключ рядка, `model.key`, `rowKey`, ключі reveal, selection і reorder) — лише в межах |n| <= 2^53−1 (D57, **Breaking**). Id, що може перевищити цю межу, сервер надсилає рядком із десяткових цифр (`"9007199254740993"`) для всіх ключів цього ресурсу; клієнт повертає ключ того ж JSON-типу, який отримав.

### 8.20 Значення залежностей у запиті опцій (0.5.0-alpha.1)

`async_select` із `dependsOn` надсилає з кожним `GET {endpoint}/options/{name}` поточні значення цих полів (D58): `values[<name>]=…`, список — `values[<name>][]=…`, boolean — `1`/`0`, `null` і порожнє — порожнє значення, об'єкти не надсилаються. Сервер читає лише залежності поля, відсутню вважає порожньою, скоупить кожне значення, а на невалідне відповідає порожнім `items`, ніколи не 422.

### 8.21 Modal-команди (0.5.0-alpha.2)

Команда `kind: "modal"` (D59) завантажує форму `GET {formRef.endpoint}` (без `endpoint` — `/_xk/form/{form}`) як plain JSON з `X-Xitekit: 1`: `key` — ключ рядка або `model.key` сторінки запису (глобальна команда ключа не має і створює запис; так само команда сторінки запису з `keyless: true`, що відкриває форму створення власника, D95), `fill[<name>]` — у кодуванні D58; `parent` із §5 не входить у контракт. Відповідь — гола форма, ключ поза скоупом — 404. Збереження — JSON-протокол форми (ніколи не 303): 422 і 409 лишають модалку відкритою. Після успіху модалка закривається, `message` — тост, далі `redirect` або оновлення місця, звідки відкрили: таблиця сторінки — partial reload `only: ["data"]`, лінивий віджет — повторний `GET url`, вбудований віджет, дашборд і сторінка запису — повний reload.

### 8.22 Атрибути select (0.5.0-alpha.6)

На `select` і `async_select` рендерер МОЖЕ прив'язати з `attrs` лише на елементі, що тримає фокус при закритому меню (нативний `<select>`, кнопка або поле вводу combobox), ніколи на меню, полі пошуку в ньому чи опціях (D63): `aria-*`, окрім стану combobox (`aria-expanded`, `aria-controls`, `aria-activedescendant`, `aria-invalid`, `aria-hidden`, `aria-busy` тощо), доступного імені (`aria-label`, `aria-labelledby`) і посилань на id (`aria-describedby`, `aria-errormessage`, `aria-owns`, `aria-details`, `aria-flowto`); `data-*`, окрім зарезервованих для рендерера `data-xk-*`; `title`. Решта імен ігнорується (`role`, `tabindex`, `dir`, `lang`, атрибути текстового поля, імена типізованих ключів). Власний атрибут рендерера завжди важливіший за `attrs`. Імена порівнюються без урахування регістру; числа й булеві значення на `aria-*`/`data-*` — як JSON-текст, `title` — лише рядок. Сервер НЕ МАЄ класти в `attrs` замаскованого поля значення чи похідне від нього; на полі з `masked: true` рендерер не прив'язує нічого. Рендерер МОЖЕ не прив'язувати нічого. Схема `attrs` не змінюється.

### 8.23 Період порівняння delta (0.5.0-alpha.7)

`delta` у stat (вбудованому чи у відповіді lazy stat) МОЖЕ мати `label` — період порівняння як локалізований сервером простий текст в один рядок, від 1 до 60 кодових точок, не порожній і без керівних символів (`"vs last month"`; D64). Лише період, без чисел: числа форматує клієнт (D19). Рендерер МУСИТЬ показати його екранованим видимим текстом після зміни, щоб допоміжні технології читали його один раз у порядку: напрям, зміна, `label`; не лише в підказці, переносити, а не обрізати. Якщо період неочевидний, сервер ПОВИНЕН назвати його в `delta.label` або в `label` самого stat. Об'єкт `delta` закритий, тож рендерер на старішій схемі з валідацією відхилить `label`: сервер надсилає його лише рендерерам від 0.5.0-alpha.7.

### 8.24 Версія для оптимістичного блокування (0.5.0-alpha.10)

`model` форми МОЖЕ мати `version` (`form.schema.json#/$defs/lockVersion`) — непрозорий токен конкурентності від сервера, 1–128 символів `[A-Za-z0-9._~-]`; це не HTTP `ETag` (D67). Якщо завантажена модель його має, блокуванням є `version`, а не `updatedAt` (секундна точність не ловить два збереження в одну секунду); `updatedAt` поруч МОЖЕ бути відсутнім. Клієнт МУСИТЬ повертати його без змін у `saveRequest.version` і не розбирати; після 200 бере новий з `saveResponse.model.version` або перезавантажує форму. Оновлення без `version` для такої моделі НЕ МОЖНА застосувати як незаблоковане (409). Сервер SHOULD надсилати `version` клієнтам від 0.5.0-alpha.10, якщо записи змінюються частіше ніж раз на секунду (об'єкти закриті: старим клієнтам — лише `updatedAt`). Токен, похідний від вмісту запису, МУСИТЬ бути MAC під секретом сервера, якщо будь-яке поле приховане чи замасковане; рекомендовано лічильник або випадкове значення на кожен запис. Після 409 клієнт перезавантажує форму, а не повторює ті самі значення з новим токеном; для сторінкової форми після 303 сторінка несе збережені значення разом з поточною `version`.

### 8.25 Breaking-пакет 0.6.0 (D68)

**Breaking.** (1) Кожне JSON-число у wire-схемах — ціле в межах `safeInteger`; дробове значення — канонічний десятковий рядок (`common.schema.json#/$defs/decimal`), гроші — `money.schema.json`: `scalar`, значення `attrs` і `formRef.fill`, `v` комірки, значення фільтрів і межі діапазонів (тож і `meta.filters`, і `default`), `value` reveal, значення diff; `min`/`max` текстового поля — safe integer або десятковий рядок, `step` — ціле ≥ 1 або додатний десятковий рядок (`"0.01"`). Клієнт не перетворює десятковий рядок на двійковий float для порівняння чи округлення. (2) Навігаційні посилання — лише `localHref`: breadcrumbs, `back` сторінки форми, деталей і layout, `href` бренду, `href` картки stat; пункт меню веде за межі застосунку лише з `external: true`. Посилання на дані (комірки, медіа, логотип, аватар) лишаються `href`; stat `link` і раніше був `localHref`. `localHref` також відхиляє посилання лише з `?query` чи `#fragment` (зокрема `#`), `mailto:`, `tel:`; батьківський пункт меню без власної цілі — `group`. (3) `check:schema` перевіряє унікальність імен вводу форми (D28), імен фільтрів (D41) і ключів команд у межах `buttons.global`, `buttons.row`, `actions` та `buttons` сторінки деталей (D39); рендерер, що все ж отримав форму з повторами, відмовляє (D51). (4) `check:schema` перевіряє `default` фільтра (D36): числа — safe integer або десятковий рядок, дати — `YYYY-MM-DD`, текст — не порожній, без керівних символів, до 255 символів; наявний масив `options` (навіть порожній) обов'язковий для збігу. (5) `reorderRequest.keys` — `maxItems: 500`. (6) Partial reload МУСИТЬ містити `errors` (`{}` без помилок).

### 8.26 Кілька таблиць на сторінці (0.6.0-alpha.3)

`tableFeatures.history` (D72, лише lazy-віджети): стан віджета (`page`, `perPage`, `sort`, `filter[...]`, `search`, `search[...]`, `strict` увімкнених можливостей) зберігається в URL сторінки під плоским префіксом `{id}[` (id віджета): `filter[x]` → `{id}[filter][x]`. Ключі зіставляються й переписуються як рядки, ніколи не розбираються у вкладені об'єкти. Рендерер читає їх при кожному рендері й надсилає на `url` віджета голими параметрами; лише після відповіді (застарілі відповіді відкидаються) переписує з `meta` разом зі збереженими порожніми формами (D36), без значень за замовчуванням, і замінює запис історії та `url` Inertia-сторінки без запиту; якщо URL перевищив би 2048 символів `localHref`, стан віджета лишається в пам'яті. Сервер сторінки їх ігнорує й повертає query без змін у `url` сторінки та `Location`; id history-віджета не буває `filter`, `search`, `sort`, `page`, `strict`. Endpoint віджета перевіряє як завжди: на 422 віджет показує помилку, прибирає названий фільтр (з `default` — шле порожню форму) і повторює запит один раз. Вибір, токени й заблоковані значення в URL не потрапляють. Вектори: `fixtures/widget-query/namespace/case.json`.

### 8.27 Дочірні форми і незбережені зміни (0.6.0-alpha.4)

D73: дочірня форма відкривається з `create`/`edit` поля `async_select` модалкою поверх батьківської (сторінка чи модалка лишається змонтованою — «назад» без втрат), до 3 рівнів. `formRef.fillFrom` передає поточні значення полів батька як `fill` у query завантаження (лише ключові поля: `select`, `async_select`, `radio`, `checkbox`, `boolean`, `datetime`, `time`, числовий `text`; не masked, не `sensitive`, не `visible: false`; сервер фільтрує allowlist). `formRef.parent` — непрозорий handle сервера (D66-гігієна; прив'язаний до актора, login-сесії, форми батька, поля, ref, дочірньої форми, запису чи завантаження батька, глибини; не ротується, живе, доки живе login-сесія і запис батька; сервер щоразу перевіряє доступ до форми й запису батька), іде лише в заголовку `X-Xitekit-Parent`, ніколи в URL чи тілі; сервери й проксі не логують цей заголовок, відповіді — `no-store`. `edit` завантажує `key` = поточне значення поля (скоуп вирішує). Нерозпізнаний handle: однаково 404 для load/options/resolve/validate/upload, 422 для save; клієнт не повторює запит без заголовка. Успішний save дочірньої форми повертає `model:{key,label}`. Guard: `modal.confirmDirtyClose`, `page.confirmDirtyLeave`.

### 8.28 Модель безпеки (0.6.0-alpha.5)

Нормативний розділ — `docs/security.md` (D74): принципи (сервер вирішує, відсутнє замість прихованого, заборонено за замовчуванням, дескриптори замість стану, одна відповідь на відмову, секрети не залишають сервер), перевірки доступу кожного endpoint, що ніколи не йде по дроту, заголовки (`Cache-Control: no-store`, `Referrer-Policy: same-origin`, `nosniff`, CSP), `encryptHistory`/`clearHistory` Inertia, обов'язки рендерера, стан conformance. Новий необов'язковий `saveResponse.secret` `{label, value}` — секрет, створений збереженням, показується один раз лише в JSON-відповіді модалки (не в props, `xk.notify`, flash чи логах). Query сторінки серіалізується WHATWG urlencoded (`URLSearchParams`), тож `&`, `=`, `#`, `%` у ключах і значеннях нічого не впорскують.
