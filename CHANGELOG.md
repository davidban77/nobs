# Changelog

## [0.3.0](https://github.com/davidban77/nobs/compare/v0.2.1...v0.3.0) (2026-12-29)


### Features

* a nobs.toml that nobs refuses is listed with its reason ([913f06e](https://github.com/davidban77/nobs/commit/913f06e97f108532e795bbce62913efce58cd229))
* **core:** a device's kind comes from the source of truth ([8f419e8](https://github.com/davidban77/nobs/commit/8f419e8fa2fff3a928d5751331a5a19b2b987f8c))
* **tui:** graphs, links and text widths are right, and the guide matches the screen ([abca01a](https://github.com/davidban77/nobs/commit/abca01ad401070de75f2ccc098f84713805dd47d))
* **tui:** the flap is offered truthfully, and every question is one box ([69781f4](https://github.com/davidban77/nobs/commit/69781f401ac0b8dda66b3e2a1238676ba12cc416))
* **tui:** what you set stays visible, and a key says what to do ([2fe824e](https://github.com/davidban77/nobs/commit/2fe824ef8b7612d401d837d5bd49f1ce93a8b2da))


### Bug Fixes

* **cli:** the preflight's flap stays down long enough to be logged ([4a1b89a](https://github.com/davidban77/nobs/commit/4a1b89a1f9983f33451198e375d5efffe04e8902))
* **core:** no error text shows the login of an address ([87c9ab0](https://github.com/davidban77/nobs/commit/87c9ab09439814b6e0a4d561614eac53b28c577d))
* nobs shows no password with a slash in it, and no BGP state it did not read ([cf72ed3](https://github.com/davidban77/nobs/commit/cf72ed35fb8dbd68e96de5a286f16402644e24f2))
* **tui:** a pick in the chooser opens the whole environment ([15d2d74](https://github.com/davidban77/nobs/commit/15d2d74ba3388cbeb2b98549c99ce6e1c4ed32d8))
* **tui:** the first screen says truly where nobs is ([bcaa21d](https://github.com/davidban77/nobs/commit/bcaa21d80eb48d79cbcc0652c537490ce2ad1bde))
* **tui:** the screen shows what is open and offers only what works there ([9071142](https://github.com/davidban77/nobs/commit/90711426a389980c7ed87b97b9cb04a0e9dd77e1))


### CI/CD

* bump googleapis/release-please-action from 5.0.3 to 5.0.4 ([#108](https://github.com/davidban77/nobs/issues/108)) ([4ba4570](https://github.com/davidban77/nobs/commit/4ba4570f41499e477b8c93e1498dd54806a88ea2))
* bump taiki-e/install-action from 2.91.1 to 2.91.6 ([#109](https://github.com/davidban77/nobs/issues/109)) ([ddfe368](https://github.com/davidban77/nobs/commit/ddfe36888c10696430b999504826e4ad096cc5bf))


### Miscellaneous

* **deps:** bump tokio to 1.55.0, russh to 0.66.2 and libc to 0.2.192 ([#123](https://github.com/davidban77/nobs/issues/123)) ([ab25af4](https://github.com/davidban77/nobs/commit/ab25af4b4f11e7287151c06b9666b10776e80ff7))

## [0.2.1](https://github.com/davidban77/nobs/compare/v0.2.0...v0.2.1) (2026-12-21)


### CI/CD

* bump taiki-e/install-action from 2.90.16 to 2.91.1 ([#100](https://github.com/davidban77/nobs/issues/100)) ([613381f](https://github.com/davidban77/nobs/commit/613381fa21d57b90c1f1828e616b3c213478282f))


### Miscellaneous

* **deps:** bump tokio to 1.54.2, serde-saphyr to 3.1.0 and rand to 0.10.5 ([#107](https://github.com/davidban77/nobs/issues/107)) ([9e9bd21](https://github.com/davidban77/nobs/commit/9e9bd212aed59b5a260346f7a63e1cbfd27a30ed))

## [0.2.0](https://github.com/davidban77/nobs/compare/v0.1.0...v0.2.0) (2026-12-20)


### ⚠ BREAKING CHANGES

* **core:** read nobs.toml as an environment everywhere
* **cli:** remove the form nobs <workshop> <command>

### Features

* **cli:** add the plain commands of the environment ([3e4a689](https://github.com/davidban77/nobs/commit/3e4a6893c324dce617d66d7c22ed423a2110a00c))
* **cli:** addresses are links in a terminal ([8c991ef](https://github.com/davidban77/nobs/commit/8c991efcc84a849a93981536df1f5dfbfd39b7c1))
* **cli:** every write passes the rule of nobs.toml ([375fdfd](https://github.com/davidban77/nobs/commit/375fdfd8e49847729cbe1e657f164a5800522540))
* **cli:** flap runs in the simulator or over SSH, one command ([5d490fd](https://github.com/davidban77/nobs/commit/5d490fdd843fdb42d0422f46e6315c8bf7109847))
* **cli:** load the source of truth from load_from, locally unless asked ([291e77f](https://github.com/davidban77/nobs/commit/291e77fe9c18952aaeedc276e3676a3b8a0fda16))
* **cli:** name the environment with --environment and NOBS_ENVIRONMENT ([7f12c9f](https://github.com/davidban77/nobs/commit/7f12c9f75a25cf2b614d6dd68699a7d85c37d41c))
* **cli:** nobs action list and nobs action run ([448ced1](https://github.com/davidban77/nobs/commit/448ced1c8e921e8a44d27c88634ec454d40d2335))
* **cli:** print tables and checks styled on a terminal ([b5b8f16](https://github.com/davidban77/nobs/commit/b5b8f161fb85438417b299bcd612fa95aef8cfd1))
* **cli:** remove the form nobs &lt;workshop&gt; &lt;command&gt; ([b40b633](https://github.com/davidban77/nobs/commit/b40b633a68ebb2829715348a30e35d7de2cff427))
* **cli:** say in nobs --help how to reach the commands of a workshop ([590cdac](https://github.com/davidban77/nobs/commit/590cdac35a0abed5388a135609bc828fe9c1fd2b))
* **cli:** show the environment and say environment everywhere ([536d471](https://github.com/davidban77/nobs/commit/536d471b1e74db575419bd1cdb7fa6bbaa6be85b))
* **cli:** the commands' styled output as drawn ([0c89130](https://github.com/davidban77/nobs/commit/0c89130b8a1db68a6e6f2e5c565a3f79f0d18468))
* **core:** give every folder nobs finds a source of truth ([b487140](https://github.com/davidban77/nobs/commit/b487140a040eafa0c8dfc7472c10293ac82aff85))
* **core:** one map of metric and label names, overridable in nobs.toml ([951d9ce](https://github.com/davidban77/nobs/commit/951d9cebfcac08a49b972cb7ae9174b58506fbb6))
* **core:** one table of actions and one rule for read and write ([7aa4753](https://github.com/davidban77/nobs/commit/7aa47535c1f3c7bd300500038dff4b39ff854bc9))
* **core:** read nobs.toml as an environment everywhere ([7172a11](https://github.com/davidban77/nobs/commit/7172a111441f079be1bfc3bd2d05a642d4c1e09d))
* **core:** read nobs.toml as an environment in blocks ([fd24b27](https://github.com/davidban77/nobs/commit/fd24b27542a893e2fc72ff161a5e635c363cd53d))
* **tui:** a and the space bar open the action menu ([b496d4b](https://github.com/davidban77/nobs/commit/b496d4b0f46722da0f5dd534ed55d6b3c5c65fed))
* **tui:** a row that opens something ends with › ([f3b2489](https://github.com/davidban77/nobs/commit/f3b248970eeabb59e1734b7da45107984c396940))
* **tui:** a theme with colour roles and four depths ([196a44f](https://github.com/davidban77/nobs/commit/196a44f3b4caffadf81e2023abde2fb21b306126))
* **tui:** a trail in the header says where you are ([e7a17e1](https://github.com/davidban77/nobs/commit/e7a17e12b37530b3f240f6607f6fe55bf122b2f7))
* **tui:** an inside look at the selected service ([6e51377](https://github.com/davidban77/nobs/commit/6e51377a4cd97405563084c23ca81c800ebcb8b9))
* **tui:** draw a kind of data only when the metrics have it ([fecb91c](https://github.com/davidban77/nobs/commit/fecb91c41dd157c3ffb35474521d6cfaf807ab04))
* **tui:** draw every state as a mark and a word ([3e15993](https://github.com/davidban77/nobs/commit/3e159934e6efde2ff4adab20098ff29b4cfbd932))
* **tui:** draw every style of the screen through the theme ([867103f](https://github.com/davidban77/nobs/commit/867103f3b860e6ab62b55a0eabf5bb58bbe045b7))
* **tui:** keep a short history of what the graphs draw ([cf14c6b](https://github.com/davidban77/nobs/commit/cf14c6b6604b7043698fcab89cff166722169107))
* **tui:** name and delimit each block of the header ([c7eac35](https://github.com/davidban77/nobs/commit/c7eac355b0e338b54d514134a0f9365365fd1674))
* **tui:** one table style everywhere ([946407f](https://github.com/davidban77/nobs/commit/946407f964bd81838234de8342f8c85b8b955ef5))
* **tui:** one way to move on every workbench ([745c8e5](https://github.com/davidban77/nobs/commit/745c8e5261c1e27587b31d541f3ed286651e13f5))
* **tui:** popups, the run pane and the bottom line in the new look ([2a9fb92](https://github.com/davidban77/nobs/commit/2a9fb9238d3ca58781a354caba66e831c9228d54))
* **tui:** restart a service, follow its logs, open a shell in it ([a1569b8](https://github.com/davidban77/nobs/commit/a1569b8ddb36711573c8fbdf758d936b8466525a))
* **tui:** say environment on the screen ([3005cf3](https://github.com/davidban77/nobs/commit/3005cf337d2d5f3d2b66057f203c76f5eb60d029))
* **tui:** short hints, a short help and a notice for every key ([ae28457](https://github.com/davidban77/nobs/commit/ae284574e29e776e3c31b6e7e51a495e638b8d99))
* **tui:** show the versions of the back-ends on the header's dim line ([6d685ef](https://github.com/davidban77/nobs/commit/6d685ef879916f95f2d375e3186f227b2e603806))
* **tui:** symbols and emoji with one setting ([277642c](https://github.com/davidban77/nobs/commit/277642c4fb97a2d63240033236de0c5ae71e09cf))
* **tui:** tables as wide as their columns, details in two columns when wide ([bc91e86](https://github.com/davidban77/nobs/commit/bc91e863e00e7ab788b51d44b0d7a51c428eff40))
* **tui:** tabs drawn as tabs ([0ea5b21](https://github.com/davidban77/nobs/commit/0ea5b2108e7ef8ffab91e23b4017394dd98fc56d))
* **tui:** the action menu offers the table's actions of the selected thing ([922c368](https://github.com/davidban77/nobs/commit/922c368fcb8119aab13f0608784e0bf7f03afeac))
* **tui:** the action menu scrolls ([2eb3179](https://github.com/davidban77/nobs/commit/2eb317948b06055100613575441ffffdd5c5cddd))
* **tui:** the action menu shows the rule, the screen says what is simulated ([574c32b](https://github.com/davidban77/nobs/commit/574c32be408b9fc1ec008c63d5ad7b9ca0a9dd24))
* **tui:** the device detail in sections and tables ([39bd9e0](https://github.com/davidban77/nobs/commit/39bd9e0866b4c9649aaafadd41457bf359949e6a))
* **tui:** the device overview shows its small graphs ([4a65f41](https://github.com/davidban77/nobs/commit/4a65f4165dd4b3e90ce103632ca063d09b70447d))
* **tui:** the lab workbench and the chooser in the new look ([d255393](https://github.com/davidban77/nobs/commit/d255393b883064d71b230831fa0f43be0ea45a38))
* **tui:** the observability workbench in the table style ([5d35bac](https://github.com/davidban77/nobs/commit/5d35bac3787c6198a625b12f71cc2f322bb84eac))
* **tui:** the observability workbench opens with four panels and graphs ([0dab3d0](https://github.com/davidban77/nobs/commit/0dab3d082e47de5405b18bfae8595433716d2f32))
* **tui:** the services workbench in sections and tables ([8b67459](https://github.com/davidban77/nobs/commit/8b674599d82ab80cb13caa7aed5b1545a2946e26))
* **tui:** the services workbench lists the services of one environment ([59744b5](https://github.com/davidban77/nobs/commit/59744b52b7b5b42595cdb56bbf2af619537a07bf))
* **tui:** the traffic chart and small graphs as drawn ([1f00a69](https://github.com/davidban77/nobs/commit/1f00a698cb25688c69ec958f752ab91e3f0c2ff1))


### Bug Fixes

* **cli:** plain words for an empty source of truth, the flap and the addresses after up ([753b7c7](https://github.com/davidban77/nobs/commit/753b7c726fff18b12540dce86f5f9451d8838998))
* **cli:** settle the first review of the plain commands ([5923a81](https://github.com/davidban77/nobs/commit/5923a8159d089544053ab93bb2921b209c84bbdc))
* **cli:** settle the review of the styled output ([7a0d51b](https://github.com/davidban77/nobs/commit/7a0d51bab7619420fbb2e066bd478b114c956cca))
* **cli:** settle the third review of the environment ([2f403da](https://github.com/davidban77/nobs/commit/2f403da7da8a860a30c2ba4c04321166d4260e63))
* **cli:** setup writes only into the environment it is given ([b4ecba3](https://github.com/davidban77/nobs/commit/b4ecba3a2d2beb834602a0d097755dc82b28f0ff))
* **cli:** the commands' tables and hints as drawn ([219e549](https://github.com/davidban77/nobs/commit/219e54937b33ecfbf41e4ff8ef0639accb15959b))
* **core:** settle the second review of the environment ([0d35741](https://github.com/davidban77/nobs/commit/0d3574131bc6d08877847005c0695df9c5cec482))
* **deps:** serde_json 1.0.157 and curve25519-dalek 5.1.0 for four advisories ([b386341](https://github.com/davidban77/nobs/commit/b386341aecda10ab561d2fe8c7ef791ff66a920c))
* **env:** hide the values of .env pairs from Debug output ([79c6bf2](https://github.com/davidban77/nobs/commit/79c6bf27fdf515b720be56cdb1aba4eac0c5ff54))
* every write goes through the rule of the right environment ([dc45975](https://github.com/davidban77/nobs/commit/dc45975b04e507576c6b7cd8960bb28d8bde5738))
* measured widths and one home for links ([3bcb3bc](https://github.com/davidban77/nobs/commit/3bcb3bc97c0100a59f3f0c681aeaf0db19ffb7a1))
* name the systems on the dim line, fit boxes to the terminal ([09d361b](https://github.com/davidban77/nobs/commit/09d361bc6acdc7cad898d7f0afbe1c0a3158eaf3))
* one grid, the action menu at its real size, and an address without its login ([8f93d7e](https://github.com/davidban77/nobs/commit/8f93d7e45a3874bc74315b9d7e8e77b944a0b83a))
* one time format, every build log folded, the guide as built ([e3c6c78](https://github.com/davidban77/nobs/commit/e3c6c785c36328831764fbab187418fbf07a2d7a))
* remaining time of an hour or more in the hour form ([4f6fd38](https://github.com/davidban77/nobs/commit/4f6fd386ff70f2af43fb0f631e5d2d7b29936224))
* settle the review of the actions ([bcec810](https://github.com/davidban77/nobs/commit/bcec810ec744733e201b2e539e8ec7076c167963))
* the flap form uses the command's defaults in the simulator ([e4e5a04](https://github.com/davidban77/nobs/commit/e4e5a04466b06e7e7446e4201c89ec465adabe49))
* the last findings of the check of the review fixes ([6163980](https://github.com/davidban77/nobs/commit/6163980d783503a05bc30a439d2bc1d44264fc9d))
* the screen asks before down and maintenance, and every screen write passes the rule ([f1852b4](https://github.com/davidban77/nobs/commit/f1852b4f3177c609c21c5a5f4e7fa02705c05f88))
* the words the screen and the commands show ([f4e6b2d](https://github.com/davidban77/nobs/commit/f4e6b2d2f2f6e9eb4d270c44412d7fba11b8d71b))
* **tui:** attention above the graphs, session words from the map, one firing count ([d7905c0](https://github.com/davidban77/nobs/commit/d7905c02709ece3c8d8fc9ce755d23ecd77f46d6))
* **tui:** clean logs, a fuller short help, alerts told apart, graphs at the right edge ([30a2c35](https://github.com/davidban77/nobs/commit/30a2c35b8272b9ea8187b9ed383cd52d1d7782f9))
* **tui:** draw no services tab line in a lab without services ([85fb32b](https://github.com/davidban77/nobs/commit/85fb32b7a18267e755470ff22cb77ee865c3400f))
* **tui:** graphs fill their row, one word for each state ([92002ff](https://github.com/davidban77/nobs/commit/92002ff53f00d99c9c6d793a439e7215c6f6a9b8))
* **tui:** hide the Sonda API key from the Debug form of SondaTarget ([324b6a8](https://github.com/davidban77/nobs/commit/324b6a82e64d02fefee7514cf97cceee29155527))
* **tui:** keep the lines up word equal to the place of the terminal view ([0ef2ab2](https://github.com/davidban77/nobs/commit/0ef2ab269fd2b13ee627a3fefead3ba1354b018d))
* **tui:** no silent row in the action menu and no silent key ([ae2e86b](https://github.com/davidban77/nobs/commit/ae2e86b50f1a299a3896fcb8eaaf6f871dea112e))
* **tui:** offer f pause in a logs view only when it has lines ([9c9bc17](https://github.com/davidban77/nobs/commit/9c9bc171a853c028a2c965bae7a780669e27590b))
* **tui:** settle the review of moving and the open marks ([82e1e95](https://github.com/davidban77/nobs/commit/82e1e9506a9ca0f1d146b513867a90a54aa9b22f))
* **tui:** settle the review of the header and the marks ([bc2f903](https://github.com/davidban77/nobs/commit/bc2f903f8dcc4f2c2b9c87b25f3cdbee312f44e0))
* **tui:** settle the review of the look pass ([ea1ad63](https://github.com/davidban77/nobs/commit/ea1ad634ab07449a949b7f38b1ebfca5fa0e5975))
* **tui:** settle the review of the navigation ([7453ae7](https://github.com/davidban77/nobs/commit/7453ae7800ff26d547607e2ccc78050ecaca1ae3))
* **tui:** settle the review of the observability graphs ([029a22e](https://github.com/davidban77/nobs/commit/029a22e54895702b636df1efbf84bdb31f8d99b4))
* **tui:** settle the review of the overview, the versions and the guide ([0b947ce](https://github.com/davidban77/nobs/commit/0b947ce20e0f491ea6444d977500da924eb593ce))
* **tui:** settle the review of the services workbench ([da3e1e4](https://github.com/davidban77/nobs/commit/da3e1e4c61155c7ef893bb5aa7dbdb1c6fc3b74f))
* **tui:** settle the second review of the look pass ([2b1f9ed](https://github.com/davidban77/nobs/commit/2b1f9eda56246b5373e5a3c98db6771482271d91))
* **tui:** style the title key hints and test focus by border style ([763e337](https://github.com/davidban77/nobs/commit/763e3375546632799fc4169653e5a377176f761a))
* **tui:** take the header's source of truth word from the start ([a69c55a](https://github.com/davidban77/nobs/commit/a69c55a709f558623b4130be14ff547d5d03e446))
* **tui:** the devices list at full width, proofs of focus and silenced rows ([4e67662](https://github.com/davidban77/nobs/commit/4e676627aa019ce1165a09ebc489c1117271b4f4))
* **tui:** the header's second line gives room to the trail ([adaf1ca](https://github.com/davidban77/nobs/commit/adaf1ca7e7ca333fbe0a130eea8d6a5ee9e06850))
* **tui:** the left side of a wide detail gets more room ([387b6b7](https://github.com/davidban77/nobs/commit/387b6b7036965dda0a7ad55dd02a3c042bf00a53))
* **tui:** the menu clear of its row, a command to type, the flap form's numbers ([4329d2a](https://github.com/davidban77/nobs/commit/4329d2a8b5278936e09b3b2c393be8095101e11c))
* **tui:** the menu word of a form, wider graphs, whole alert names, the chart at the bottom, a service's lines wrapped ([e5e60c2](https://github.com/davidban77/nobs/commit/e5e60c26984200b9fab429d4d716436a30a45b26))
* **tui:** the role word fits in the services list ([3ce4aff](https://github.com/davidban77/nobs/commit/3ce4aff249cae9823e661d94a3e0f6e894343aad))
* **tui:** the screen holds the terminal's interrupt from open to close ([9e94fd8](https://github.com/davidban77/nobs/commit/9e94fd8c89467cca04295768c34a7c193875c2df))
* **tui:** words in the state cells ([4ec8f6d](https://github.com/davidban77/nobs/commit/4ec8f6d95afb1103142124027d3aebbe6d36d9a4))
* write is allowed on this machine, the risky actions still confirm ([ec12126](https://github.com/davidban77/nobs/commit/ec121265d904af768272c7c1ea7fed81f358fb3d))


### Documentation

* actions and the rule ([d8ac5b2](https://github.com/davidban77/nobs/commit/d8ac5b23f8715ae08ce57fb6d8ae5a4abc03acea))
* an interrupt sent from outside does not close the screen ([37af638](https://github.com/davidban77/nobs/commit/37af6389348d87fd821808a9cbbd66dd34da0bde))
* describe releases without a stored token ([b8f72de](https://github.com/davidban77/nobs/commit/b8f72de204572d3b525dda0146dfa134ad9d6653))
* describe the found data, the history and the graphs ([32692d3](https://github.com/davidban77/nobs/commit/32692d3f5cb1c22156f272cc132c363bb0f6038b))
* describe the four changes a user sees in the README ([4c267c6](https://github.com/davidban77/nobs/commit/4c267c6ff6471c2e36db6bc2937af1fdb82fa6a6))
* describe the header, the marks, styled output and setup ([125cb05](https://github.com/davidban77/nobs/commit/125cb05e6bf05b0b1ccbeadc6f29b808064142e3))
* describe the new way to move on the screen ([432f915](https://github.com/davidban77/nobs/commit/432f915409270710f2feccfb4b1bd019e0ae2cc9))
* say accent border where the guide said double border ([2941055](https://github.com/davidban77/nobs/commit/2941055261bf8198307ca4934e13a8f410b6b7b9))
* state who makes tags and releases ([f8288c3](https://github.com/davidban77/nobs/commit/f8288c34fa2c7a31945343397346db970de9139b))
* the colours of the screen ([0112a5e](https://github.com/davidban77/nobs/commit/0112a5e373d23f3b4630c112ef24b7f465fa48f8))
* the guide as the code behaves ([3d073bc](https://github.com/davidban77/nobs/commit/3d073bc8033fcd2c4a29e63344924dd082906462))
* the help texts and the guide in plain words ([99d20aa](https://github.com/davidban77/nobs/commit/99d20aa44e687858a9c1f2ec2d3dbb80f282edcf))
* the services workbench ([25eeee9](https://github.com/davidban77/nobs/commit/25eeee9c7c01da6cb2479a966317509e83508cfe))


### Refactoring

* **core:** keep the network words in an exhaustive match ([fa52ba6](https://github.com/davidban77/nobs/commit/fa52ba64ced96c4ffc8b196c2c9a0800740848af))
* **core:** one place says which kinds are which platform ([a099a89](https://github.com/davidban77/nobs/commit/a099a892bca5edb92b5ef8f4008c481e18192073))
* **core:** one place says which kinds are which platform ([230a9e8](https://github.com/davidban77/nobs/commit/230a9e8af0a8e0927704bd98069bbb3e68a4ae92))
* count intended lines in one function and give the dropped probe result its reason ([d85f3ac](https://github.com/davidban77/nobs/commit/d85f3ac07d21157e86a08672e2b92d2751d373dd))
* show why the screen may drop the result of removing its check folder ([45181e2](https://github.com/davidban77/nobs/commit/45181e2313f71cf9946276c1f0d28bd92b39d72b))
* **tui:** a turn wraps the run lines once; one measure ([c7a1973](https://github.com/davidban77/nobs/commit/c7a1973bd57a49c4c825a4ce2d1248779188eab1))
* **tui:** a turn wraps the run lines once; one measure ([e8d4bb0](https://github.com/davidban77/nobs/commit/e8d4bb04277b8dd057f61db4600f03cd683052b5))
* **tui:** name the typed-text type for what it holds ([e705ac4](https://github.com/davidban77/nobs/commit/e705ac492361933faf2875aee22544c38e15a36f))
* **tui:** terminal hints carry their condition; drawing copies no screen ([a04088f](https://github.com/davidban77/nobs/commit/a04088f0a92b876e7c986815d1482adf1b6bcd1a))
* **tui:** terminal hints carry their condition; drawing copies no screen ([b4b3507](https://github.com/davidban77/nobs/commit/b4b35072bb9782a6809cf1f1712511c4d7f62aba))


### CI/CD

* bump taiki-e/install-action from 2.90.3 to 2.90.16 ([9ccf9e7](https://github.com/davidban77/nobs/commit/9ccf9e7cde56482f5394d72443aec7e9c023c10e))
* bump taiki-e/install-action from 2.90.3 to 2.90.16 ([b7126d8](https://github.com/davidban77/nobs/commit/b7126d8bca0305bd4f561d77ca8b693adc1cc03d))
* Dependabot leaves vt100 alone until tui-term supports a newer one ([c87b17c](https://github.com/davidban77/nobs/commit/c87b17c2ef3077254fb52ddc14c75568207332e8))
* Dependabot leaves vt100 alone until tui-term supports a newer one ([f52b033](https://github.com/davidban77/nobs/commit/f52b0336c9c2b77e10c89bf4ff60600f0010b491))
* find the release of a tag with gh release view ([4867171](https://github.com/davidban77/nobs/commit/4867171b08d7215d36b5e4071e0b5af3c334d312))
* let Dependabot open pull requests for new package and action versions ([11da40f](https://github.com/davidban77/nobs/commit/11da40ff46061e7bc0d5694634c89b8f056724c8))
* release with release-please ([795e45e](https://github.com/davidban77/nobs/commit/795e45e4db07f1e4c60a2ccecf8c088576f9872e))
* release without a stored token ([3e2ad25](https://github.com/davidban77/nobs/commit/3e2ad25a8c89c0a2a15d75e1d3c70d9c1cf1b160))
* release without a stored token ([21d6c8f](https://github.com/davidban77/nobs/commit/21d6c8f624c60233df3feb9f70aad61dfdf5b190))
* run the macOS jobs on main and on tags only ([38ae3af](https://github.com/davidban77/nobs/commit/38ae3afb278c87a505db187afdb3a7191e0fcad4))
* run the macOS jobs on main and on tags only ([366f52c](https://github.com/davidban77/nobs/commit/366f52cddf4bfe4eb28c5499ed3cdf5b2972d4be))
* run the nobs file of each release archive ([b3ef50d](https://github.com/davidban77/nobs/commit/b3ef50d2378a151aa1a4e9d184ec26a004e2df7f))


### Miscellaneous

* add the MIT licence ([b562130](https://github.com/davidban77/nobs/commit/b562130ae38619ce280d41722dceeb3ee7dd2103))
* add the MIT licence ([1f349b4](https://github.com/davidban77/nobs/commit/1f349b4b393058af13a6c1fd34d9f25e2d64f0de))
* **deps:** bump clap from 4.6.7 to 4.6.10 ([7e43a6c](https://github.com/davidban77/nobs/commit/7e43a6c8d99dbdd88b6976bdddfcf7fc7ca6389e))
* **deps:** bump clap from 4.6.7 to 4.6.10 ([9073bc1](https://github.com/davidban77/nobs/commit/9073bc1e5f3dea0601692e63a489d4c3cf8eea28))
* **deps:** bump serde-saphyr from 2.1.1 to 3.0.0 ([55b2c42](https://github.com/davidban77/nobs/commit/55b2c42591940545407c868c6df5487667f59541))
* **deps:** bump serde-saphyr from 2.1.1 to 3.0.0 ([ac41fe6](https://github.com/davidban77/nobs/commit/ac41fe6f46a3c2e83fa851e083d3667443e6c0ec))
* **deps:** bump toml from 1.2.0+spec-1.1.0 to 1.2.3+spec-1.1.0 ([d23c1bf](https://github.com/davidban77/nobs/commit/d23c1bfa9d431443a5d386a99be6aa4581d978ff))
* **deps:** bump toml from 1.2.0+spec-1.1.0 to 1.2.3+spec-1.1.0 ([8d81638](https://github.com/davidban77/nobs/commit/8d81638d357236beed84f6a287390616683ceb47))
* **deps:** bump ureq from 3.5.1 to 3.6.0 ([99c51d5](https://github.com/davidban77/nobs/commit/99c51d5028865cc38ad2e769f69f3505ad3c8eb4))
* **deps:** bump ureq from 3.5.1 to 3.6.0 ([76dc6a0](https://github.com/davidban77/nobs/commit/76dc6a044e433bb117dcbd5433f1c9ef608e1f63))
* **deps:** move p521 off an advisory and six crates off withdrawn versions ([1e548c3](https://github.com/davidban77/nobs/commit/1e548c30e73591016a73b153a969d74fdc6f8c56))
* **deps:** move russh to 0.66.1 and name the algorithms it offers ([4a8747a](https://github.com/davidban77/nobs/commit/4a8747a3f8992acd337c05ce7dd26b21396ee421))
