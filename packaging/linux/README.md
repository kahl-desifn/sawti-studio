# sawti studio

Local speech-to-text for audio and video. The web UI is compiled into the
binary, so the package ships one file.

## Run it

    sawti-studio

Your browser opens on http://127.0.0.1:8080. The first run downloads the
Whisper model (about 1.6 GB) and the speech detector into
`~/.local/share/sawti-studio/models`; later runs start straight away.

The same thing is in your desktop menu as "sawti studio". The terminal
window shows download progress and the server log; closing it stops the
server.

## Options

    sawti-studio --help

The common ones:

- `--port 8080` port to listen on
- `--no-browser` do not open a browser
- `--models-dir DIR` keep models somewhere else
- `--model PATH` use a specific Whisper model file

## Run it as a user service

    systemctl --user enable --now sawti-studio
    xdg-open http://127.0.0.1:8080

Logs: `journalctl --user -u sawti-studio -f`

## Uninstall

    sudo apt remove sawti-studio
    rm -rf ~/.local/share/sawti-studio

## License

MIT. Source and issues: https://github.com/kahl-desifn/sawti-studio
