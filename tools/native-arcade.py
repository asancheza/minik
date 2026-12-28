#!/usr/bin/env python3
"""Play the original arcade clients through PS/2 in private canonical Minik guests."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, move, provision, screenshot, send, upgrade

read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]


def boot(guest, socket):
    monitor = Monitor(socket)
    monitor.socket.settimeout(30)
    read_for(guest, 6)
    waiting = guest.transcript.decode(errors="replace")
    assert "Command line" in waiting and "MINIK 0.1" not in waiting, waiting
    key(monitor, "down")
    key(monitor, "ret")
    guest.until("minik> ", timeout=120)
    return monitor


class Play:
    def __init__(self, guest, monitor, root, mode, scale, music_dock=False):
        self.guest, self.monitor, self.root, self.mode, self.scale = guest, monitor, root, mode, scale
        self.x, self.y = 640 * scale, 400 * scale
        self.index = 0
        self.dock_count = 11 if music_dock else 10

    def shortcut(self, app, marker):
        index = {"Mines": 5, "Tetris": 6, "Arcade": self.dock_count - 1}[app]
        left = (1280 - (self.dock_count * 76 + 24)) // 2
        self.click(left + 44 + index * 76, 720, marker)

    def snap(self, name):
        self.index += 1
        return screenshot(self.monitor, self.root / f"{self.mode}-{self.index:02}-{name}.ppm")

    def action(self, code, marker):
        self.guest.pending.clear()
        key(self.monitor, code)
        output = self.guest.until(marker, timeout=60)
        self.guest.until("minikwm: repaint complete", timeout=60)
        return output

    def pointer(self, x, y):
        x, y = x * self.scale, y * self.scale
        move(self.monitor, x-self.x, y-self.y)
        self.x, self.y = x, y

    def click(self, x, y, marker, button="left"):
        self.pointer(x,y)
        self.guest.pending.clear()
        self.monitor.command("input-send-event", {"events": [
            {"type": "btn", "data": {"button": button, "down": True}}]})
        self.guest.until(marker, timeout=60)
        self.guest.until("minikwm: repaint complete", timeout=60)
        self.monitor.command("input-send-event", {"events": [
            {"type": "btn", "data": {"button": button, "down": False}}]})
        time.sleep(0.2)

    def state(self):
        lines = re.findall(rf"arcade kind={re.escape(self.mode)}[^\r\n]*",
                           self.guest.transcript.decode(errors="replace"))
        assert lines, "missing production game trace"
        return lines[-1]

    def restart(self, marker):
        self.click(142,160,marker)
        self.snap("mouse-restart")


def snake(play):
    play.snap("ready-to-start")
    play.action("spc","paused=false")
    moving = play.snap("playing")
    assert b"\x57\xd8\xc3" in moving[2], "actual green snake not painted"
    play.action("p","paused=true")
    frozen = play.state()
    time.sleep(0.8)
    read_for(play.guest,0.3)
    assert play.state()==frozen, "paused native snake advanced"
    play.snap("paused")
    play.restart("state=Playing paused=true")
    assert "len=3" in play.state()
    play.action("spc","paused=false")
    play.guest.until("state=Lost",timeout=60)
    play.guest.until("minikwm: repaint complete",timeout=60)
    play.snap("wall-loss")
    play.restart("state=Playing paused=true")
    return {"timed_movement":True,"pause":True,"wall_loss":True,"restart":True}


def sokoban(play):
    play.snap("level-one")
    play.action("right","moves=1 pushes=1 won=false")
    play.action("right","moves=2 pushes=2 won=true")
    play.snap("level-clear")
    play.action("u","moves=1 pushes=1 won=false")
    play.snap("undo")
    play.action("right","won=true")
    play.action("n","level=1 moves=0 pushes=0 won=false")
    play.snap("level-two")
    play.restart("level=1 moves=0 pushes=0 won=false")
    return {"pushes":True,"level_win":True,"undo":True,"next_level":True,"restart":True}


def breakout(play):
    play.snap("serve")
    play.click(470,450,"serving=false")
    play.guest.until("score=10",timeout=90)
    play.guest.until("minikwm: repaint complete",timeout=60)
    play.snap("brick-score")
    play.action("p","paused=true")
    frozen=play.state()
    time.sleep(0.8);read_for(play.guest,0.3)
    assert play.state()==frozen,"paused ball advanced"
    play.snap("paused")
    play.restart("score=0 lives=3 bricks=40")
    assert "serving=true" in play.state()
    return {"mouse_paddle_serve":True,"timed_ball":True,"brick_collision_score":True,"pause":True,"restart":True}


def tiles(play):
    play.snap("two-tiles")
    for i in range(24):
        play.guest.pending.clear()
        key(play.monitor,("left","down","right","up")[i%4])
        read_for(play.guest,0.4)
        state=play.state()
        if int(re.search(r"score=(\d+)",state)[1])>0:
            play.guest.until("minikwm: repaint complete",timeout=60)
            break
    assert int(re.search(r"score=(\d+)",play.state())[1])>0,"real moves did not merge tiles"
    play.snap("merged-score")
    play.action("p","paused=true");play.snap("paused")
    play.restart("score=0 tiles=2")
    return {"real_slide_merge_spawn":True,"score":True,"pause":True,"restart":True}


def connect4(play):
    play.snap("empty-board")
    for i,col in enumerate([0,1,0,1,0,1,0]):
        play.click(120+col*48+24,208+24,f"moves={i+1}")
    assert "state=Won(1)" in play.state(),play.state()
    play.snap("player-one-wins")
    play.restart("moves=0 player=1 state=Playing")
    return {"mouse_columns":True,"two_players_gravity":True,"win":True,"restart":True}


def sudoku(play):
    play.snap("givens")
    play.click(120+2*32+16,208+16,"cursor=2 value=0")
    play.action("n","note-mode=true")
    play.action("4","notes=16")
    play.snap("pencil-notes")
    play.action("n","note-mode=false")
    play.action("5","value=5")
    assert int(re.search(r"conflicts=(\d+)",play.state())[1])>0
    play.snap("conflict-red")
    play.action("x","value=0")
    play.action("4","value=4")
    assert "conflicts=0" in play.state()
    play.snap("valid-digit")
    play.restart("cursor=0 value=5 notes=0 note-mode=false")
    return {"mouse_selection":True,"notes":True,"digit_conflicts":True,"erase":True,"restart":True}


def prism(play):
    palette=(0x57d8c3,0xf9b75e,0xf77777,0x8fa9ff,0xeb8adc,0xa1d7f0)
    width,height,pixels=play.snap("original-grove")
    cells=[]
    for i in range(64):
        x=(120+i%8*40+20)*play.scale
        y=(208+i//8*40+20)*play.scale
        color=int.from_bytes(pixels[(y*width+x)*3:(y*width+x)*3+3],"big")
        assert color in palette,(i,hex(color))
        cells.append(color)
    def matched(board):
        return any(board[i]==board[i+1]==board[i+2] for i in range(64) if i%8<6) or \
            any(board[i]==board[i+8]==board[i+16] for i in range(48))
    valid,invalid=None,None
    for a in range(64):
        for b in (a+1,a+8):
            if b>=64 or b==a+1 and a//8!=b//8:continue
            trial=cells.copy();trial[a],trial[b]=trial[b],trial[a]
            if matched(trial):valid=valid or (a,b)
            else:invalid=invalid or (a,b)
    assert valid and invalid
    def select(i,marker):
        play.click(120+i%8*40+20,208+i//8*40+20,marker)
    select(invalid[0],f"from=Some({invalid[0]})")
    select(invalid[1],"notice=No match - no move spent")
    assert "score=0 moves=20" in play.state()
    play.snap("invalid-swap-no-cost")
    play.action("x","from=None")
    select(valid[0],f"from=Some({valid[0]})")
    select(valid[1],"moves=19")
    play.guest.until("phase=Idle",timeout=90)
    play.guest.until("minikwm: repaint complete",timeout=60)
    assert int(re.search(r"score=(\d+)",play.state())[1])>=30,play.state()
    play.snap("real-match-cascade-score")
    play.action("p","paused=true")
    frozen=play.state()
    time.sleep(0.8);read_for(play.guest,0.3)
    assert play.state()==frozen
    play.snap("paused")
    play.restart("score=0 moves=20 phase=Idle")
    play.action("right","cursor=1")
    play.action("ret","from=Some(1)")
    play.action("x","from=None")
    play.snap("keyboard-selection")
    return {"pixel_inferred_swap":True,"invalid_swap_no_cost":True,"actual_match_score":True,
            "cascade_settled":True,"pause":True,"restart":True,"keyboard_selection":True}


def defense(play):
    play.snap("original-isometric-valley")
    def place(index,marker):
        x,y=index%10,index//10
        play.click(344+(x-y)*28,244+(x+y)*14,marker)
    place(33,"notice=Road - keep the route clear")
    assert "gold=90" in play.state()
    place(23,"towers=1")
    place(35,"towers=2")
    play.action("right","cursor=36")
    play.action("right","cursor=37")
    play.action("down","cursor=47")
    play.action("ret","towers=3")
    assert "gold=0" in play.state()
    place(24,"notice=Need 30 gold")
    assert "towers=3" in play.state()
    play.snap("three-real-archer-defenses")
    play.click(150,528,"state=Playing")
    play.guest.until("shots=1",timeout=60)
    play.guest.until("minikwm: repaint complete",timeout=60)
    play.snap("real-arrows-and-enemies")
    play.guest.until("score=100",timeout=90)
    play.guest.until("minikwm: repaint complete",timeout=60)
    play.snap("kill-reward-score")
    play.action("p","paused=true")
    frozen=play.state()
    time.sleep(0.8);read_for(play.guest,0.3)
    assert play.state()==frozen,"paused defense advanced"
    play.snap("paused")
    play.action("p","paused=false")
    play.guest.until("state=Won",timeout=120)
    play.guest.until("minikwm: repaint complete",timeout=60)
    assert "kills=18 score=1800" in play.state(),play.state()
    assert "city=100 wave=3" in play.state(),play.state()
    play.snap("city-saved-three-waves")
    play.restart("gold=90 city=100 wave=0 towers=0")
    play.action("spc","state=Playing")
    play.guest.until("state=Lost",timeout=120)
    play.guest.until("minikwm: repaint complete",timeout=60)
    assert "city=0" in play.state() and "score=0" in play.state()
    play.snap("undefended-city-falls")
    play.restart("gold=90 city=100 wave=0 towers=0")
    return {"mouse_and_keyboard_placement":True,"invalid_road_and_cost":True,"real_projectiles":True,
            "kill_reward_score":True,"three_wave_victory":True,"undefended_defeat":True,"pause":True,"restart":True}


GAMES={"snake":snake,"sokoban":sokoban,"breakout":breakout,"2048":tiles,"connect4":connect4,"sudoku":sudoku,"prism":prism,"defense":defense}

def lower_menu(play):
    choices=tuple(GAMES)+("mines","tetris")
    frozen={}
    def choose(index,retained=False):
        play.click(256 if index%2==0 else 524,466+index//2*32,
                   f"arcade: selected kind={choices[index]} retained={str(retained).lower()}")
        play.mode=choices[index]
    play.snap("lower-upward-menu")
    for index,mode in enumerate(choices):
        choose(index)
        if mode=="snake":
            play.action("spc","paused=false");play.action("p","paused=true")
        elif mode=="sokoban":
            play.action("right","moves=1");play.action("right","won=true")
        elif mode=="breakout":
            play.click(470,450,"serving=false");play.action("p","paused=true")
        elif mode=="2048":
            for n in range(24):
                key(play.monitor,("left","down","right","up")[n%4]);read_for(play.guest,0.4)
                if int(re.search(r"score=(\d+)",play.state())[1])>0:break
            assert int(re.search(r"score=(\d+)",play.state())[1])>0
            play.action("p","paused=true")
        elif mode=="connect4":
            play.click(144,232,"moves=1");play.action("p","paused=true")
        elif mode=="sudoku":
            play.click(200,224,"cursor=2")
            play.action("n","note-mode=true");play.action("4","notes=16")
            play.action("p","paused=true")
        elif mode=="prism":
            play.click(140,228,"from=Some(0)");play.action("p","paused=true")
        elif mode=="defense":
            play.click(372,314,"towers=1");play.action("p","paused=true")
        elif mode=="mines":
            play.click(136,228,"flags=1",button="right")
            play.click(168,228,"cursor=1 paused=false")
            assert int(re.search(r"revealed=(\d+)",play.state())[1])>0
            play.snap("real-revealed-field")
            if "state=Playing" in play.state():
                play.action("p","paused=true")
        elif mode=="tetris":
            play.action("spc","filled=4")
            play.snap("real-settled-block")
            play.action("p","paused=true")
        frozen[mode]=play.state()
        play.snap("real-game-retained")
        play.action("g",f"arcade kind={mode}")
    for index,mode in enumerate(choices):
        choose(index,True)
        assert play.state()==frozen[mode],(mode,play.state(),frozen[mode])
        play.action("g",f"arcade kind={mode}")
    # Keyboard reaches every item too; selection wraps from the last to the first.
    for index,mode in enumerate(choices):
        current=play.mode
        play.action("right",f"arcade kind={current}")
        play.action("ret",f"arcade: selected kind={mode} retained=true")
        play.mode=mode
        assert play.state()==frozen[mode]
        play.action("g",f"arcade kind={mode}")
    # Existing dock shortcuts share the same original model instances.
    play.shortcut("Mines","applications: opened Minesweeper existing=true")
    legacy=re.findall(r"game=mines[^\r\n]*",play.guest.transcript.decode(errors="replace"))[-1]
    revealed=re.search(r"revealed=(\d+)",frozen["mines"])[1]
    assert f"safe={revealed} flags=1 " in legacy,legacy
    play.snap("original-mines-shortcut")
    play.shortcut("Arcade","applications: opened Arcade existing=true")
    play.shortcut("Tetris","applications: opened Tetris existing=true")
    legacy=re.findall(r"game=tetris[^\r\n]*",play.guest.transcript.decode(errors="replace"))[-1]
    for field in ("x","y","score","lines"):
        value=re.search(rf"{field}=(-?\d+)",frozen["tetris"])[1]
        assert f"{field}={value} " in legacy,legacy
    play.snap("original-tetris-shortcut")
    play.shortcut("Arcade","applications: opened Arcade existing=true")
    play.action("r","filled=0")
    play.action("p","paused=true")
    play.action("g","arcade kind=tetris")
    play.snap("lower-menu-all-ten")
    return {"mouse_items":list(choices),"keyboard_items":list(choices),"all_states_retained":True,
            "shared_original_shortcuts":True,"restart_from_menu":True,"lower_upward_menu":True}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--evidence",type=Path,required=True)
    parser.add_argument("--cpus",type=int,choices=(2,4),default=2)
    parser.add_argument("--scale",type=int,choices=(1,2),default=1)
    parser.add_argument("--modes",default=",".join(GAMES))
    parser.add_argument("--menu-only",action="store_true")
    parser.add_argument("--music-dock",action="store_true",
                        help="Verify the coherent eleven-item Music/Arcade Dock")
    args=parser.parse_args()
    modes=[] if args.menu_only else args.modes.split(",")
    assert all(mode in GAMES for mode in modes)
    args.evidence.mkdir(parents=True,exist_ok=True)
    root=Path(tempfile.mkdtemp(prefix=f"arcade-{args.cpus}-{args.scale}-",dir=args.evidence)).resolve()
    blank,disk=root/"blank.img",root/"arcade.img"
    provision(blank)
    qargs=("-vga","std","-global","VGA.vgamem_mb=32")
    guest=Minik(iso=args.iso,disk=blank,network=False,cpus=args.cpus,qmp=root/"format.sock",qemu_args=qargs)
    monitor=None
    try:
        monitor=boot(guest,root/"format.sock");guest.halt()
    finally:
        if monitor:monitor.close()
        (root/"format.log").write_bytes(guest.transcript);guest.close()
    stripped=root/"minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy","--strip-all",args.binary,stripped],check=True)
    additions=[f"/data/minikwm={stripped}"]
    if args.scale==2:
        additions += [f"/data/{name}={ROOT/'apps/assets'/name}" for name in ("mono-large.bin","inter-gray-32.bin")]
    upgrade(blank,disk,additions=additions)
    guest=Minik(iso=args.iso,disk=disk,network=False,cpus=args.cpus,qmp=root/"play.sock",qemu_args=qargs)
    monitor=None
    result={"cpus":args.cpus,"ram_mib":128,"scale":args.scale,"elf_sha256":hashlib.sha256(args.binary.read_bytes()).hexdigest(),
            "games":{},"own_frames_syscall193":[]}
    try:
        monitor=boot(guest,root/"play.sock")
        compatibility=guest.command("probe games")
        assert "typed keys, legacy mappings and partial-sequence quit OK" in compatibility,compatibility
        baseline=free_pages(guest.command("mem"))
        profile="--desktop-profile" if args.scale==2 else ""
        for mode in modes:
            send(guest,f"/data/minikwm --trace --scale {args.scale} {profile} {mode} &")
            ready=guest.until("arcade: ready",timeout=120)+guest.until("\n",timeout=30)
            pid=int(re.search(r"display: acquired pid=(\d+)",ready)[1])
            guest.until("minikwm: ready",timeout=30)
            play=Play(guest,monitor,root,mode,args.scale,args.music_dock)
            result["games"][mode]=GAMES[mode](play)
            read_for(guest,0.3);guest.pending.clear()
            output=guest.command("top",timeout=60)
            row=re.search(rf"^{pid} \d+ \d+ (\d+) .* minikwm$",output,re.M)
            assert row,output
            frames=int(row[1]);limit=2048 if args.scale==2 else 512
            assert frames<=limit,(frames,limit)
            result["own_frames_syscall193"].append({"kind":mode,"frames":frames,"limit":limit})
            key(monitor,"f10");guest.until("minikwm: stopped",timeout=90)
            read_for(guest,0.4);guest.pending.clear()
            assert free_pages(guest.command("mem"))==baseline,"game/display/process resources leaked"
        # Exercise the real in-client chooser, not just command-line modes.
        send(guest,f"/data/minikwm --trace --scale {args.scale} {profile} {'arcade' if args.menu_only else 'games'} &")
        ready=guest.until("minikwm: ready",timeout=120)
        pid=int(re.search(r"display: acquired pid=(\d+)",ready)[1])
        menu=Play(guest,monitor,root,"menu",args.scale,args.music_dock)
        if args.menu_only:
            result["lower_menu"]=lower_menu(menu)
            read_for(guest,0.3);guest.pending.clear()
            output=guest.command("top",timeout=60)
            row=re.search(rf"^{pid} \d+ \d+ (\d+) .* minikwm$",output,re.M)
            assert row,output
            frames=int(row[1]);limit=2048 if args.scale==2 else 512
            assert frames<=limit,(frames,limit)
            result["own_frames_syscall193"].append({"kind":"arcade-menu","frames":frames,"limit":limit})
        else:
            menu.snap("chooser")
            menu.click(524,466,"arcade: selected kind=sokoban")
            menu.snap("chosen-sokoban")
            menu.action("g","arcade kind=sokoban")
            menu.snap("returned-chooser")
            menu.shortcut("Arcade","applications: opened Arcade existing=true")
            menu.snap("dock-retained-chooser")
        key(monitor,"f10");guest.until("minikwm: stopped",timeout=90)
        read_for(guest,0.4);guest.pending.clear()
        assert free_pages(guest.command("mem"))==baseline
        assert b"arcade store unmap:" not in guest.transcript,"retained state arena did not unmap"
        result.update(chooser_mouse_keyboard=True,dock_retains_game=True,baseline_free=baseline,final_free=baseline)
        (root/"evidence.json").write_text(json.dumps(result,indent=2)+"\n")
        guest.halt()
        print(f"PASS original native arcade {result}\nEvidence: {root}")
    finally:
        if monitor:monitor.close()
        (root/"serial.log").write_bytes(guest.transcript);guest.close()
        if (root/"evidence.json").exists():
            blank.unlink()
            disk.unlink()


if __name__=="__main__":
    main()
