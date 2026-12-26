# 从零部署上线（一步一步照着做）

这份文档假设你**从来没建过网站、没用过服务器**，只要会点鼠标、会复制粘贴命令，就能把博客完整部署上线。

全程只需一台联网的电脑 + 一个能收邮件的邮箱。**Cloudflare 版必须开通 R2 对象存储**（用来存文章里粘贴的图片），文档第 5 步会手把手教你开通。

## 开始前先准备什么

| 要准备              | 用来干什么                             | 怎么弄     |
| ---------------- | --------------------------------- | ------- |
| 一个常用邮箱           | 注册下面三个账号、收验证邮件和告警邮件               | 见第 1 步  |
| DNSHE 免费域名       | 给博客一个网址，不用花钱买域名                   | 见第 2 步  |
| Cloudflare 账号    | 免费 hosting + CDN + HTTPS + R2 存图片 | 见第 3 步  |
| Cloudflare R2    | 存放文章里的图片、附件                       | 见第 5 步  |
| Resend 账号        | 发邮箱验证码和安全告警邮件                     | 见第 6 步  |
| Node.js 22+      | 在本机运行一键部署脚本                       | 见第 7 步  |
| Python 3（可选但建议装） | 第 11 步初始化 R2 用量账本                 | 见第 11 步 |

> **费用说明**：DNSHE 域名免费；Cloudflare 免费计划免费；R2 开通时要绑定支付方式（信用卡 / PayPal / Apple Pay / Google Pay 任选一种），但页面显示 **$0 / 月**，只在免费额度（10 GB 存储、100 万次写、1000 万次读）**用超了**才扣钱。项目自带 80% 邮件告警和超额拒写闸门，不会悄悄超支。实际费用以 Cloudflare 账单为准。

---

## 第 1 步：确认你的邮箱能用

三个网站都要发验证邮件，用**同一个邮箱**最省事，推荐 **Gmail、Outlook、QQ 邮箱、163 邮箱** 中你平时能登录的一个。

各家支持的邮箱如下：

| 网站              | 支持用来注册的邮箱                                                                |
| --------------- | ------------------------------------------------------------------------ |
| **DNSHE**（免费域名） | 谷歌 Gmail、微软 Outlook/Hotmail、腾讯 QQ、网易 163/126、苹果 iCloud、雅虎、新浪、搜狐、EDU 教育邮箱 |
| **Cloudflare**  | 任意能收信的邮箱（Gmail / Outlook / QQ / 163 都可以）                                 |
| **Resend**      | Google 一键登录、GitHub 一键登录，或邮箱 + 密码注册                                       |

**注意**：验证邮件有可能被当成垃圾邮件，注册时如果没收到，先去「垃圾邮件 / 广告邮件」文件夹找一下。国内邮箱收境外邮件偶尔慢，等 1～2 分钟再刷新。

---

## 第 2 步：去 DNSHE 免费领一个域名

1. 浏览器打开 **<https://www.dnshe.com/>**
2. 点右上角 **「免费注册 / Sign Up」**（或「登录」→「注册账户」）
3. 填用户名、邮箱、密码；点 **「发送验证码」** → 去邮箱复制验证码填回来 → 勾选同意服务条款 → 点 **「注册账户」**
4. 登录后进入 **「域名管理 / 免费域名」**，点 **「注册新域名」**
5. 选一个根域名后缀，常用的有：
   - `.ccwu.cc（推荐）`、`.de5.net`（都常用于个人博客）
   - `.cc.cd`、`.us.ci`、`.bot.cd`
   - 以你控制台里实际显示的列表为准
6. 在「请输入您想要使用的域名前缀」里填一个没被占用的名字，比如 `myblog`，点 **「检查域名」**
7. 显示可用后点 **「确认注册 / 立即注册」**，你会得到一个完整域名，例如：**`myblog.de5.net`**（下文都把它叫「你的域名」）

**两件一定要做的事**：

- **记下到期时间**：免费域名的有效期**以 DNSHE 控制台「到期时间」为准**（例如 `.ccwu.cc` 注册时可直接选 10 年，不是只能 1 年）。建议同时绑定能收信的邮箱（或 Telegram）开启到期提醒，别靠记忆。
- **记下完整域名**（例如 `myblog.de5.net`），后面第 3、9 步都要用。

> 小提示：域名越短越好记，尽量别带数字和横杠。免费域名适合个人博客，不能用于国内 ICP 备案，也不要用来发营销邮件。

---

## 第 3 步：注册 Cloudflare 账号

1. 浏览器打开 **<https://dash.cloudflare.com/sign-up>**
2. 填第 1 步准备好的邮箱和密码，按提示完成人机验证，点 **「创建账户 / Create Account」**
3. 去邮箱找到 Cloudflare 的验证邮件，点里面的验证链接
4. 回到 **<https://dash.cloudflare.com/>** 登录
5. 如果界面是英文，点**右上角人形小图标** → **「设置 / Settings」→「语言 / Language」** → 选 **「简体中文」**，后面照着中文菜单点就行

---

## 第 4 步：把域名交给 Cloudflare 托管（拿到免费 HTTPS 和 CDN）

这一步是把 DNSHE 给你的域名「指」到 Cloudflare，让 Cloudflare 帮它加速并自动签发 HTTPS 证书。

1. 在 Cloudflare 控制台首页点 **「添加站点 / Add a site」**
2. 输入第 2 步拿到的完整域名（如 `myblog.de5.net`，**不要带 `https://`**），点 **「继续」**
3. 选择 **「Free 免费计划」**，点继续（不要选付费套餐）
4. 页面会显示 Cloudflare 分配给你的 **两个名称服务器（NS）地址**，长得像 `xxx.ns.cloudflare.com` 和 `yyy.ns.cloudflare.com`，**把这两个地址完整复制下来**
5. 打开另一个标签页，登录 **<https://www.dnshe.com/>** → **「域名管理」** → 点你刚注册的域名 → 点 **「DNS 服务器 / Nameservers」**（或「修改 NS」）
6. 选 **「自定义 DNS / Custom DNS」**，把刚才复制的两个 NS 地址分别粘进去，点 **「保存」**
7. 回到 Cloudflare 刚才的页面，点 **「检查名称服务器 / Check nameservers」**
8. 等待生效（一般几分钟到半小时，偶尔更久）。当状态变成绿色的 **「Active / 活动」**，就托管成功了

> 如果 Cloudflare 提示「该域名后缀不支持」，换一个 DNSHE 后缀（优先试 `.de5.net`）重新注册一个域名再做这一步。  
> 等状态变绿之前，先别急着改 DNS 解析记录。

---

## 第 5 步：开通 Cloudflare R2 对象存储（必做）

**文章里粘贴的图片就存在这里**，必须先开通订阅，否则无法上传图片。

1. 登录 Cloudflare 控制台，左侧菜单点 **「存储和数据库」→「R2 对象存储」**（英文：Storage & databases → R2）
2. 如果是第一次进入，点蓝色按钮 **「将 R2 订阅添加到我的账户」**
3. 确认页面显示 **「当前应付总计：$0.00」**，点 **「将 R2 订阅添加到我的账户」**
4. 进入「激活 R2」页面，选择一种支付方式（信用卡 / PayPal / Apple Pay / Google Pay 任选），填写账单信息（姓名、国家/地区、地址按实际填），勾选同意条款，点 **「激活 R2」**
   - 这一步只是绑定扣费方式以防超额，**$0 / 月，不会扣钱**
5. 看到 **「购买完成 / 订阅已激活」** 后点 **「继续前往 R2」**
6. 点 **「创建存储桶 / Create bucket」**：
   - 存储桶名称填：**`msxt-media`**（小写、别带空格，必须和这个名字一致）
   - 位置选 **Automatic / 自动**
   - 存储类别选 **Standard / 标准**（不要选 Infrequent Access）
   - 点 **「创建」**

> 如果第 10 步的一键脚本提示桶已存在，属正常，直接继续即可（脚本会自动跳过已存在的桶）。

---

## 第 6 步：注册 Resend 并拿到邮件 API Key

用来发登录验证码、安全告警邮件（比如有人扫描你的站点时给你发提醒）。

1. 浏览器打开 **<https://resend.com/>**
2. 点 **「Sign Up / 注册」**，可以用 **Google / GitHub 一键登录**，也可以用邮箱 + 密码注册；按提示去邮箱点验证链接
3. 登录后，左侧菜单点 **「API Keys」→「Create API key」**
4. 弹窗里：Name 填 `msxt`，Permission 选 **「Sending access / 仅发送」**，Domain 选 **「All domains」**，点 **「Add / 创建」**
5. 页面会显示一串以 **`re_` 开头的密钥**，**只显示这一次**！立刻点复制，先存到记事本或密码管理器里，稍后填进项目配置

> **注意**：这串 `re_...` 密钥等于你邮箱的发送权限，别发到聊天、截图或公开仓库里。万一泄露，回 Resend 的 API Keys 页面撤销重建即可。  
> 刚开始可以先不验证自己的发信域名，用 Resend 自带的 `onboarding@resend.dev` 发件（只能发给注册 Resend 时用的那个邮箱，刚好够管理员自己收验证码和告警）。以后想发给任意邮箱，再去 Resend 的 **Domains** 添加并验证你自己的域名。

---

## 第 7 步：安装电脑上的运行环境

按你的系统选一种：

**Windows**：

1. 打开 \*\*<https://nodejs.org/\*\*，下载> **LTS 版（22.x 及以上）**，双击安装包一路「下一步」
2. 按 `Win + R` 输入 `cmd` 回车打开**命令提示符**，输入 `node -v` 回车，看到 `v22.x.x` 就装好了
   > 后面所有命令都在这个 **cmd 窗口**里执行。不要用 PowerShell：Windows 默认执行策略会拦住 `npx.ps1`，报「无法加载文件 npx.ps1，因为在此系统上禁止运行脚本」。

**macOS**：

1. 打开「终端」，输入 `/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"` 装 Homebrew（已装可跳过）
2. 再输入 `brew install node`，然后 `node -v` 看到 `v22.x.x` 即可

**Linux（Ubuntu / Debian）**：

```bash
curl -fsSL https://deb.nodesource.com/setup_22.x | sudo -E bash -
sudo apt install -y nodejs
node -v
```

> Cloudflare 部署**不需要装 Rust、不需要装 Docker**，只要 Node.js。

---

## 第 8 步：下载项目代码，生成私有配置

1. 打开**命令提示符（cmd，Windows）**&#x6216;终端（macOS / Linux），进入你想放代码的文件夹，例如桌面：
   ```bash
   cd Desktop
   ```
2. 下载代码：
   ```bash
   git clone https://github.com/hushuyuan1315/msxt.git msxt
   cd msxt
   ```
   > 如果电脑没装 git：Windows 到 <https://git-scm.com/> 下载安装一路下一步；装完重新打开终端再执行上面命令。也可以直接在 GitHub 页面点 **Code → Download ZIP** 解压成 `msxt` 文件夹。
3. **生成私有配置**（R2 默认已开启，不用再带环境变量，所有系统都执行同一条）：
   ```bash
   node scripts/deploy.mjs init
   ```
   看到 `[3/3] 完成` 就好。这一步会自动生成三个**不入库的私有文件**：
   - `.env.deploy`（你的域名、后台入口、密钥）
   - `msxtfronted/.env.local`
   - `msxtworker/wrangler.toml`（已经自动写好 R2 绑定）
4. 用记事本或 VS Code 打开项目根目录的 **`.env.deploy`**，填这三行（其他行不用动）：
   ```ini
   DOMAIN=你的域名
   MAIL_API_TOKEN=刚才复制的 re_ 开头密钥
   MAIL_FROM=onboarding@resend.dev
   ```
   例如 `DOMAIN=myblog.de5.net`。想加人机验证（可选，推荐）就顺手填 `TURNSTILE_SITE_KEY` 和 `TURNSTILE_SECRET`，见第 12 步。
5. **保存后，重新执行一次第 3 小步的 `init` 命令**，让刚才填的域名和邮件配置写进 `wrangler.toml`（重跑不会换掉已生成的后台入口和密钥，放心）。

> 这三行里的密钥只存在你电脑的 `.env.deploy` 里，已被 `.gitignore` 挡住，不会上传到 GitHub，脚本也绝不会把它打印到屏幕上。

---

## 第 9 步：让终端登录你的 Cloudflare 账号

在项目目录里执行：

```bash
cd msxtworker
npx wrangler login
```

浏览器会自动打开 Cloudflare 授权页面，点 **「Allow / 允许」**，回到终端看到 `Successfully logged in` 就成功了。然后回到项目根目录：

```bash
cd ..
```

---

## 第 10 步：一键部署上线

在项目根目录执行：

```bash
node scripts/deploy.mjs cf
```

脚本会按顺序自动做完这些事（全程不用你手动点）：

1. 建 D1 数据库 `msxt-blog`、KV 命名空间 `SECURITY_KV`，确认 R2 桶 `msxt-media`
2. 仅按 `msxtworker/schema.sql` 建数据库表（幂等，无需额外迁移脚本）
3. 把 JWT 密钥、Resend 密钥等写入 Cloudflare Secrets（经加密通道，不打印明文）
4. 自动安装前端依赖、构建前端
5. 部署 Worker 和静态资源，绑定你的域名

看到 `[完成] Cloudflare 部署成功` 就部署好了。

**如果这一步报错**，最常见两种：

- `auth token expired`：重新执行第 9 步 `npx wrangler login` 再跑一次
- `R2 bucket not found`：回第 5 步确认 R2 订阅已激活且桶名正好是 `msxt-media`

---

## 第 11 步：初始化 R2 账本（必做，约 1 分钟）

新部署的数据库里还没有 R2 用量账本，不初始化会让图片上传返回 `507`（这是故意的保护，防止超额扣费）。因为你的桶是全新的，实际用量就是 0，照下面做：

1. 在项目根目录执行（Windows 命令提示符 cmd / macOS / Linux 都可以）：
   ```bash
   python -B msxtworker/scripts/quota_audit.py 0 0 0 --write-sql
   ```
   > 如果提示没有 python：到 <https://www.python.org/> 下载安装（勾选 Add Python to PATH），装完重新打开终端。
2. 终端会输出**一条以 `WITH actual` 开头的 SQL**，把它完整复制
3. 打开 Cloudflare 控制台 → **「存储和数据库」→「D1 SQL 数据库」→ `msxt-blog` →「控制台 / Console」**
4. 把刚才复制的 SQL 粘贴到输入框，点 **「执行 / Run」**，看到返回 4 行（`storage`、`<当月>:class_a`、`<当月>:class_b`、`audit:<当月>`，例如 2026 年 12 月是 `2026-12:class_a`）就成功了

以后每次批量传图或每个月，都按这个方法把实际用量填进 `quota_audit.py` 重新对账（用法见 [使用文档](使用文档.md) 的「R2 预算」一节）。

---

## 第 12 步（推荐）：开启 Cloudflare 安全组件（WAF、Turnstile、可选 IP 白名单）

这一步决定后台能不能挡住扫描器和别人的 Agent。注意：**如果删掉 Worker 重建，`ADMIN_ENTRY` 会变、Worker Secrets 会一起消失，旧 WAF 规则和 Turnstile 不会自动跟着迁移，必须按本步重新设置一遍**。

### 12.1 重新配置 WAF 自定义规则（含可选 IP 白名单）

Cloudflare 免费套餐包含 5 条自定义规则额度、1 条速率限制、托管规则集和 Bot Fight Mode。脚本会按**当前的高熵入口**自动重建 4 条拦截规则（第 5 条 IP 白名单默认不启用，见第 4 小步）和 1 条限速规则：

1. Cloudflare 控制台 → 点**右上角人形小图标**（不是头像）→ **「设置」** → **「用户设置 → API 凭据 → API 令牌」**（**不要点「API 密钥」**，那是拥有完整账号权限的 Global API Key，权限太大）→ 点 **「创建令牌 / Create token」**：
   - **令牌名称**填 `msxt-waf`
   - 在「策略」区点第一行 **「从头开始（Custom）」** 右边的菜单 → 选 **「从 Account 策略开始」**，资源保持「包括」= 你自己的账户（不要选「所有账户」）；在「搜索权限组……」框搜 `列表` / `Rule Lists`，只勾 **`Account Rule Lists Write`**（旧名 `Account Filter Lists Edit`，用来读写后台 IP 白名单）
   - 拉到底点 **「+ 添加新策略」→「从 Zone 策略开始」**，资源选 **「包括」=「特定区域 / Specific zone」= 你的域名**（不要选「所有区域」）；在搜索框分别搜并只勾这 2 项：`Zone WAF → Edit`（同时覆盖自定义规则与限速规则）、`Zone Settings → Read`
   - **新版 Cloudflare 已没有「Zone Rate Limits」权限组**，搜「速率限制」会显示“未找到匹配”，不用管，直接跳过
   - 令牌过期时间可选「1 年」（更安全），其余不用动
   - 点 **「继续查看摘要 / Continue to summary」→「创建令牌 / Create token」**，复制 `cfut_` 开头的令牌（只显示一次）
2. 把复制的令牌粘贴到项目根目录 **`.env.deploy`** 最后一行的 `CLOUDFLARE_API_TOKEN=` 后面并保存（域名和后台入口脚本会自己读，不用你手填）
3. 在项目根目录执行**一条命令**即可：
   ```bash
   python msxtworker/scripts/apply_waf.py
   ```
   （Windows 若 `python` 不可用就换 `py`；macOS / Linux 用 `python3`。）
4. 脚本会自动把当前公网 IP 写进 `msxtworker/scripts/allowlist.txt` 并创建 IP 清单 `msxt_admin_allow`，但**默认不启用第 5 条 IP 白名单拦截规则**：命令行拿到的 IPv4 常与浏览器实际出口（IPv6 / 代理）不同，直接 Block 容易把你自己挡在门外。高熵入口 + Turnstile + 登录限速已承担后台防护。
   - 想进一步限制为「仅自己 IP 可进后台」：在 `.env.deploy` 设 `ADMIN_IP_ALLOWLIST=1`，在浏览器分别打开 `https://api.ipify.org` 和 `https://api64.ipify.org` 查看真实出口 IPv4/IPv6，把它们写进 `msxtworker/scripts/allowlist.txt`（每行一个），再重跑本脚本即可自动创建 `MSXT-05` 拦截规则。
   - 以后换网络进不去后台：把 `ADMIN_IP_ALLOWLIST` 改回 `0` 重跑，或到域名的 **Security → Security rules**（直达：<https://dash.cloudflare.com/?to=/:account/:zone/security/security-rules>）暂停 `MSXT-05` 即可立刻恢复。


### 12.2 开启 Turnstile 人机验证（新版 Cloudflare 控制台）

给后台登录多加一层 Cloudflare 免费人机验证。**最省事的是用命令直接创建**（不用在网页里找入口；前提是先执行过第 9 步 `npx wrangler login`）：

```bash
npx wrangler turnstile widget create msxt --domain 你的域名 --mode managed
```
例如 `--domain myblog.de5.net`。命令会直接打印 **sitekey** 和 **secret** 两串值，复制下来填进 `.env.deploy` 的 `TURNSTILE_SITE_KEY=` 和 `TURNSTILE_SECRET=`，保存后按下方第 4 小步跑一次 `node scripts/deploy.mjs cf` 即可。

如果你更想在网页点：在 Cloudflare 左侧菜单直接搜 **Turnstile**（新版是账户级功能，不再按域名选；你已用上面的命令建好就不用再点网页）：

1. 进入 **Turnstile** 页面，点右上角 **「手动添加小组件」→「添加小组件」**（不要点「使用 Spin 设置」，那是给 AI Agent 用的）
2. **小组件名称**填 `msxt`；**主机名管理 → 主机名**输入 `你的域名` 并回车添加（例如 `myblog.de5.net`）；**小组件模式**保持默认「托管（推荐）」
3. 点 **「创建 / Create」**，然后把 **Site Key** 和 **Secret Key** 两串复制到 `.env.deploy`：
   ```
   TURNSTILE_SITE_KEY=你复制的SiteKey
   TURNSTILE_SECRET=你复制的SecretKey
   ```
4. 在项目根目录执行一条命令即可（脚本会自动把 Site Key 写进 `wrangler.toml`、把 Secret 写进 Cloudflare，不用再跑 `init`）：
   ```bash
   node scripts/deploy.mjs cf
   ```

> 同理，登录页的「邮箱验证码」标签也依赖第 6 步写入的 Resend Secrets（`MAIL_API_TOKEN` / `MAIL_FROM`）；重建 Worker 后若标签不见，把这两项重填即可，代码并没有坏。

### 12.3 手动打开 Bot Fight Mode 与免费托管规则集（不占自定义规则额度）

这两项是**域名级**设置，不在「右上角人形小图标 → 设置」那个**账户设置**弹窗里（那里只有 API 凭据、账单、列表、DDoS 威胁源 ASN 等账户选项）。最小权限的 WAF 令牌也不允许脚本自动开它们，所以在网页点 3 下即可：

1. 先关掉账户设置弹窗，在 Cloudflare 顶部/左侧**选中你的域名**
2. 直接打开这个官方直达页（或域名左侧 **Security → Settings**）：
   <https://dash.cloudflare.com/?to=/:account/:zone/security/settings>
3. **中文界面不要照英文文档搜 `Bot traffic`**，会显示「未找到匹配项」。点右侧 **「清除筛选器」**，在「按分组筛选」选 **「自动程序流量」**，就能看到这两项：
   - **Bot Fight 模式**（Bot Fight Mode）→ 开关设为蓝色 **On**
   - **Cloudflare 托管规则集**（Cloudflare 免费版默认开启且不可关闭，界面标「默认开启」即为已生效，不用点、也不会通过 zone 级 Rulesets API 显示，属正常）
   - 更省事：左侧「**应用程序安全 → 安全见解**」里直接点「**Bot Fight 模式未启用**」→ 在「建议操作：开启 Bot Fight 模式」处点 **开启 / 启用** 即可（若只是说明文字没有按钮，就回「安全性 → 设置」点「清除筛选器」，找 **Bot Fight 模式** 设为 **On**）

> 左侧中文菜单准确叫「**应用程序安全**」（不是「应用安全」），它下面有「安全见解」「Turnstile」「威胁与防御」等；而「安全性 → 设置」是选中域名后的页面。找不到时直接用上面的直达链接。

---

## 第 13 步：验证上线 + 第一次登录

1. 浏览器打开 **`https://你的域名`**，能看到博客首页就上线成功了
2. 打开项目根目录的 **`.env.deploy`**，找到 `ADMIN_ENTRY=` 后面那一串（这就是你的**高熵后台入口**，千万别发给别人）
3. 浏览器打开 **`https://你的域名<ADMIN_ENTRY>/login`**，例如 `https://myblog.de5.net/abc123.../login`
4. 完成图形验证码 + 滑块验证，用初始账号 **`admin` / `admin123`** 登录，**首次登录会强制改密码**（`schema.sql` 已幂等创建这个初始账号；若之前部署的库里没有 admin，执行 `cd msxtworker && npx wrangler d1 execute msxt-blog --remote --file=./schema.sql` 即可补建，不会覆盖已改过的密码）
5. 进后台点 **「↻ 发布公开快照」**，然后写一篇测试文章、直接粘贴一张图片，确认图片能上传并显示
6. 打开无痕窗口访问首页，确认新文章可见

具体怎么发文章、怎么配置站点，请看 **[使用文档](使用文档.md)**。

---

## 第 14 步：收尾与安全提醒

1. 终端执行 `npx wrangler logout` 清除本机授权凭证（下次要重新部署时再 `login`）
2. 把 `.env.deploy` 里的 `ADMIN_ENTRY`（后台入口）、`MAIL_API_TOKEN` 备份到你自己的密码管理器；**不要把这个文件发给任何人或传到 GitHub**
3. 记住 DNSHE 控制台显示的到期时间（`.ccwu.cc` 等可一次注册 10 年），按官方提醒留意续期
4. 公开聊天、截图、提 Issue 时**不要贴后台入口、Resend 密钥或 `.env.deploy` 内容**

---

## 本地运行与 Docker 运行（可选，不想上云时）

如果只想先在电脑上看效果，不需要域名、不需要 Cloudflare 账号：

**本地运行**（需 Node.js 22+ 和 [Rust](https://rustup.rs/)）：
```bash
git clone https://github.com/hushuyuan1315/msxt.git msxt
cd msxt
node scripts/deploy.mjs init
node scripts/deploy.mjs local
```
启动日志会直接打印「后台登录地址」，复制打开即可；首页是 `http://127.0.0.1:3001`。数据保存在 `msxtbackend/data/` 与 `msxtbackend/uploads/`，按 `Ctrl+C` 停止。

**Docker 运行**（只需 [Docker Desktop](https://www.docker.com/products/docker-desktop/)）：
```bash
git clone https://github.com/hushuyuan1315/msxt.git msxt
cd msxt
node scripts/deploy.mjs init
node scripts/deploy.mjs docker
```
`docker compose logs` 里会打印「后台登录地址」，首页同样是 `http://127.0.0.1:3001`；数据持久化在项目根目录 `./data` 与 `./uploads`。容器只绑定 `127.0.0.1:3001`，公网访问请接 Cloudflare Tunnel 或反向代理，不要把 3001 直接暴露到公网。

> 本地 / Docker 版如果要发邮件验证码，在 `msxtbackend/.env`（本地）或项目根目录 `.env`（Docker）里配置 163 邮箱 SMTP，详见 [使用文档](使用文档.md) 的「邮件配置」一节。

---

<a id="r2-budget"></a>
## R2 预算与每月对账（上线后维护）

R2 免费额度为 **10 GB 存储 / 100 万次 A 类操作（写、删）/ 1000 万次 B 类操作（读）/ 出口流量免费**。项目在每次写 R2 前先检查账本：

- 到 **80%** 时给管理员邮箱发告警
- 触达拒绝阈值时直接返回 `507`，**不再发出 R2 请求**，避免超支
- 后台「概览」页可随时点「刷新用量」查看当前估算

**每月对账**（建议每月 1 号，或批量传图后）：

1. Cloudflare 控制台 → **R2 对象存储 → `msxt-media`**，查看页面显示的「已用存储」（单位换算成字节，1 GB = 1,000,000,000 字节），并在用量页看本月 A / B 操作次数；注意把 `parts/` 分片和残留对象也算进去
2. 暂停上传和删除，等在途操作结束，先备份 D1 的 `quota_counters` 表
3. 在项目根目录执行，把三项依次换成刚才看到的真实数字：
   ```bash
   python -B msxtworker/scripts/quota_audit.py 实际字节数 本月A类次数 本月B类次数
   ```
   第一段 SQL 只查询差异，先粘到 D1 控制台执行核对
4. 确认无误后加上 `--write-sql` 再生成更新语句，在同一 D1 执行一次：
   ```bash
   python -B msxtworker/scripts/quota_audit.py 实际字节数 本月A类次数 本月B类次数 --write-sql
   ```
5. 看到返回 4 行即完成；**不要重放旧月份的 SQL**。其他桶、手工操作或外部程序产生的用量不会自动同步，实际费用以 Cloudflare 账单为准

---

## 私有配置与推送前自检

所有部署命令支持 `--agent`（缺配置直接报错、不交互）与 `--dry-run`（只预演不执行）。密钥只经 stdin 传给 Wrangler，绝不打印。

把项目传到 GitHub 公开仓库前，在项目根目录执行：

```bash
node scripts/deploy.mjs check
```

显示 `[通过]` 即可提交；推送前再确认 `.env.deploy`、`.env.local`、`.env`、`msxtworker/wrangler.toml` 没有被 Git 跟踪。
