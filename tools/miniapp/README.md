# The Mini App's picture

`crates/daemon/assets/miniapp-640x360.png` is the picture @BotFather asks for when a bot's Mini App
is made (640×360). The daemon sends it with its setup steps (CON-215). It is made from the site's
logo (harness-multitool.dev's `static/img/logo-dark.svg`) and `card.html`:

    cp ../harness-multitool.dev/static/img/logo-dark.svg tools/miniapp/
    google-chrome --headless=new --hide-scrollbars --force-device-scale-factor=1 --window-size=640,360 \
      --screenshot=crates/daemon/assets/miniapp-640x360.png file://$PWD/tools/miniapp/card.html
    rm tools/miniapp/logo-dark.svg
