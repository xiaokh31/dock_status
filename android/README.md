# Dock 看板安卓版

一个安装包，安卓电视、电视盒子和平板都能装。打开后全屏显示 `https://dock.bestarcca.cc`，屏幕保持常亮。

使用方法见 [RELEASE.md](RELEASE.md)，下载在仓库的 Releases 页面。

- 画面就是网页版看板。改了 `public/` 并部署后，电视和平板会自己更新，不用重新安装。
- 应用商店更新 WebView 或 Google Play 服务时，系统会关掉看板。它会马上自己重新打开，不会停在电视桌面上。
- 打不开网页时显示中英双语提示，并一直自动重试。
- 地址写死在 `BoardActivity.java` 开头的 `HOST`。
- 没有用第三方库，只申请联网权限。

## 编译

需要 JDK 17 以上和 Android SDK。

```sh
./gradlew assembleRelease      # app/build/outputs/apk/release/app-release.apk
./test/smoke.sh 安装包 截图目录 ok   # 需要先启动模拟器或连接设备
```

## 发布新版本

1. 改 `app/build.gradle` 里的 `appVersion`。
2. 合并到 `main`。GitHub Actions 会编译，在模拟的电视和平板上测试，然后自动发布 Release。

## 签名

安卓只允许用同一个签名升级已经装好的应用。签名文件放在仓库 **Settings → Secrets and variables → Actions** 的 `ANDROID_KEYSTORE` 里，内容是 PKCS12 文件的 base64。

没有设置时，分支上用临时签名编译和测试，`main` 上不会发布。
