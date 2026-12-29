# 仓库 Dock 实时看板

23 到 34 号 Dock 的红黄绿状态，一处更新，所有屏幕马上变。

| 页面 | 地址 | 谁用 |
|---|---|---|
| 看板 | `/` | 电视、电子屏、任何浏览器，中英双语，只显示，不用密码 |
| Windows 桌面版 | [Releases](https://github.com/xiaokh31/dock_status/releases) | Windows 电脑，像壁纸一样显示在桌面图标后面，说明见 [windows/](windows/README.md) |
| 操作页 | `/update` | 现场人员，中英双语，手机、平板、电脑都可以，需要共用密码 |
| 安卓版 | [Releases](https://github.com/xiaokh31/dock_status/releases) | 安卓电视、电视盒子和平板，全屏显示看板，说明见 [android/](android/README.md) |

- 红：满柜未动。黄：作业中，会写明拆柜中、出货中、卸货中、已装车、空柜或自己填的内容。绿：空闲。
- 每个 Dock 显示当前状态已经持续多久。改柜号不会重新计时，换状态才会。
- 红灯超过 24 小时（可以改）会显示“超时”。
- 结束的红灯和黄灯会进入历史记录，保留 7 天后自动删除。

看板上有个闲逛的像素仓库老板，会碎碎念催人干活。可以拖动，拖到屏幕边缘会躲起来只露头偷看，右键（触摸屏长按）有菜单。他只在格子右下角的空白处停留，不会一直挡住文字。

看板地址不设密码，知道地址的人都能看到柜号。

## 部署到 Cloudflare（免费）

1. 注册或登录 [Cloudflare](https://dash.cloudflare.com)，打开 **Workers & Pages**，点 **Create application**，选 **GitHub**，再选这个仓库。
2. 名称保持 `dock-status`，点 **Save and Deploy**。名称要和 `wrangler.jsonc` 里的一致，否则会失败。
3. 部署完后进入这个 Worker 的 **Settings**，在 **Variables and Secrets** 点 **Add**，类型选 **Secret**，名称填 `ADMIN_PASSWORD`，值填操作密码，再点 **Deploy**。
4. 打开它给的 `workers.dev` 地址就是看板，后面加 `/update` 就是操作页。

没有设置密码之前，操作页不能使用。以后改密码也在第 3 步的位置，改完后所有设备都要重新输入。

代码推送到 GitHub 后会自动重新部署，数据不会丢，电视上的看板也会自己刷新。

如果推送后没有更新，到 **Settings** 的 **Build** 里看看：GitHub 是否还连着，API token 是否可用。

## 常改的地方

- 超时小时数：Cloudflare 后台 **Variables and Secrets** 里的 `OVERDUE_HOURS`，单位是小时，不设就是 24
- 黄灯的常用选项：`public/update.js` 开头的 `ACTIVITIES`，对应的英文在 `public/common.js` 的 `ENGLISH`
- 历史筛选的分组：`public/update.js` 开头的 `DOCK_GROUPS`
- 仓库老板的台词、像素图和点名催的 Dock 范围：`public/boss.json`。网页版推送后就生效，Windows 版要发布新版本
- Dock 编号：`src/board.ts` 开头的 `FIRST_DOCK` 和 `LAST_DOCK`。它们只在第一次启动时生效，已经在用的话需要另外处理数据。

## 本地运行

需要 Node.js 22.19 或更新版本。

```sh
npm install
cp .dev.vars.example .dev.vars   # 里面是本地测试用的密码
npm run dev
npm test
```

## 结构

- `src/index.ts`：接口和权限
- `android/`：安卓电视和平板版，全屏显示网页版看板
- `src/auth.ts`：共用密码和登录 Cookie
- `src/board.ts`：状态、历史和实时推送，数据存在 Durable Object 自带的 SQLite 里
- `public/`：两个页面，没有构建步骤
- `windows/`：Windows 桌面壁纸版，用 Rust 编写
