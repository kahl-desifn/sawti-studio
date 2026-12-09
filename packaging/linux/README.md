# scribble studio

Local speech-to-text for audio and video. The web UI is compiled into the
binary, so the package ships one file.

## Run it

    scribble-studio

Your browser opens on http://127.0.0.1:8080. The first run downloads the
Whisper model (about 1.6 GB) and the speech detector into
`~/.local/share/scribble-studio/models`; later runs start straight away.

The same thing is in your desktop menu as "scribble studio". The terminal
window shows download progress and the server log; closing it stops the
server.

## Options

    scribble-studio --help

The common ones:

- `--port 8080` port to listen on
- `--no-browser` do not open a browser
- `--models-dir DIR` keep models somewhere else
- `--model PATH` use a specific Whisper model file

## Run it as a user service

    systemctl --user enable --now scribble-studio
    xdg-open http://127.0.0.1:8080

Logs: `journalctl --user -u scribble-studio -f`

## Uninstall

    sudo apt remove scribble-studio
    rm -rf ~/.local/share/scribble-studio

## License

MIT. Source and issues: https://github.com/kahl-desifn/scribble
