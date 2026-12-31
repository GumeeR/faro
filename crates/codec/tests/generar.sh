#!/bin/bash
# Vuelve a generar los clips de `datos` y las imágenes con las que se comparan. Hace falta ffmpeg 8 con x264, x265, vpx, SVT-AV1, opus y lame.
#
#   tests/generar.sh carpeta-de-salida
#
# Todo va con un hilo y en pequeño. `datos/av1c.bin` no sale de aquí: es la caja `av1C` de un vídeo de 320×180 hecho con SVT-AV1.
set -e
mkdir -p "$1"; D="$(cd "$1" && pwd)"; cd "$(mktemp -d)"
S="testsrc2=s=128x96:r=25:d=1.2"
f() { ffmpeg -loglevel error -y -threads 1 "$@" 2>&1 | grep -v Svt || true; }
# nombre, matriz de salida, rango, formato, opciones
v() { local n=$1 m=$2 r=$3 p=$4; shift 4
  f -f lavfi -i "$S,scale=out_color_matrix=$m:out_range=$r,format=$p" -colorspace $m -color_primaries $m -color_trc $m -color_range $r "$@" "$D/$n"
}
v h264_b.mp4 bt709 tv yuv420p -c:v libx264 -preset slow -crf 24 -bf 3 -g 12 -x264-params b-pyramid=normal:b-adapt=0:scenecut=0
v h264_completo.mp4 smpte170m pc yuvj420p -c:v libx264 -preset slow -crf 24 -bf 2
v h264_abierto.mp4 bt709 tv yuv420p -c:v libx264 -preset slow -crf 24 -g 10 -bf 3 -x264-params open-gop=1:b-adapt=0:scenecut=0:keyint=10:min-keyint=10
v hevc_b.mp4 bt709 tv yuv420p -c:v libx265 -preset slow -crf 24 -tag:v hvc1 -x265-params log-level=error:pools=1:frame-threads=1:info=0
for paso in 1 2; do v vp9.webm smpte170m tv yuv420p -c:v libvpx-vp9 -crf 30 -b:v 0 -auto-alt-ref 1 -lag-in-frames 16 -g 25 -pass $paso; done
v av1.mp4 bt709 tv yuv420p -c:v libsvtav1 -preset 8 -crf 30 -g 12 -svtav1-params lp=1
S="testsrc2=s=128x96:r=25:d=0.6"
f -f lavfi -i "$S,scale=out_color_matrix=bt2020:out_range=tv,format=yuv420p10le" -colorspace bt2020nc -color_primaries bt2020 -color_trc bt2020-10 -color_range tv -c:v libx265 -preset slow -crf 24 -tag:v hvc1 -x265-params log-level=error:pools=1:frame-threads=1:info=0 "$D/hevc_10bits.mp4"
f -f lavfi -i "$S,scale=out_color_matrix=bt709:out_range=tv,format=yuv420p10le" -colorspace bt709 -color_range tv -c:v libvpx-vp9 -profile:v 2 -crf 30 -b:v 0 "$D/vp9_10bits.webm"
S="testsrc2=s=176x144:r=25:d=0.4"
v h264_grande.mp4 bt709 tv yuv420p -c:v libx264 -preset slow -crf 26 -bf 2
v vp9_grande.webm smpte170m tv yuv420p -c:v libvpx-vp9 -crf 34 -b:v 0
v av1_grande.mp4 bt709 tv yuv420p -c:v libsvtav1 -preset 8 -crf 34 -svtav1-params lp=1
S="testsrc2=s=128x96:r=25:d=0.8"
f -f lavfi -i "$S,format=yuv420p10le" -c:v libx264 -profile:v high10 -crf 30 "$D/h264_10bits.mp4"
S="testsrc2=s=176x144:r=25:d=0.4"
v hevc_grande.mp4 bt709 tv yuv420p -c:v libx265 -preset slow -crf 28 -tag:v hvc1 -x265-params log-level=error:pools=1:frame-threads=1:info=0
# Sonido: silencio, y a la décima de segundo empieza un tono de 440 Hz.
T="aevalsrc=if(gte(t\,0.1)\,0.4*sin(2*PI*440*t)\,0)"
a() { local n=$1 r=$2; shift 2; f -f lavfi -i "$T|0.5*if(gte(t\,0.1)\,0.4*sin(2*PI*440*t)\,0):s=$r:d=0.6" "$@" "$D/$n"; }
a tono_aac.mp4 44100 -c:a aac -b:a 64k
a tono_heaac.mp4 44100 -c:a aac_at -profile:a 4 -b:a 48k
a tono_opus.webm 48000 -c:a libopus -b:a 48k
a tono_opus.mp4 48000 -c:a libopus -b:a 48k
a tono_mp3.mp4 44100 -c:a libmp3lame -b:a 64k
a tono_mp3_22k.mp4 22050 -c:a libmp3lame -b:a 32k
a tono_vorbis.webm 44100 -c:a vorbis -strict -2 -b:a 64k
a tono_flac.mp4 44100 -c:a flac
a tono_flac.mka 48000 -c:a flac -sample_fmt s32
# Seis canales, cada uno con su tono: izquierda, derecha, centro, graves, izquierda detrás y derecha detrás.
six() { local n=$1; shift; f -f lavfi -i "aevalsrc=0.3*sin(2*PI*300*t)|0.3*sin(2*PI*500*t)|0.3*sin(2*PI*700*t)|0.3*sin(2*PI*60*t)|0.3*sin(2*PI*1100*t)|0.3*sin(2*PI*1300*t):c=5.1:s=48000:d=0.4" "$@" "$D/$n"; }
six tono_seis_aac.mp4 -c:a aac -b:a 192k
six tono_seis_opus.webm -c:a libopus -b:a 192k
six tono_seis_flac.mp4 -t 0.17 -c:a flac

# Las referencias: lo que da ffmpeg al pasar cada clip a RGB, sin suavizar el color entre píxeles. De cada uno, la imagen 7 entera y la media de cada cuadro de
# 16×16 de todas.
python3 - "$D" <<'FIN'
import subprocess,sys,os
D=sys.argv[1]; FLAGS='accurate_rnd+full_chroma_int+neighbor+bitexact'
clips={'h264_b.mp4':('bt709','tv'),'h264_completo.mp4':('bt601','pc'),'h264_abierto.mp4':('bt709','tv'),'hevc_b.mp4':('bt709','tv'),'hevc_10bits.mp4':('bt2020','tv'),'h264_10bits.mp4':('bt601','tv'),'vp9.webm':('bt601','tv'),'vp9_10bits.webm':('bt709','tv'),'av1.mp4':('bt709','tv')}
W,H=128,96
for name,(m,r) in clips.items():
    raw=subprocess.run(['ffmpeg','-loglevel','error','-i',f'{D}/{name}','-vf',f'scale=in_color_matrix={m}:in_range={r}:out_range=pc:flags={FLAGS},format=rgb24','-fps_mode','passthrough','-f','rawvideo','-'],capture_output=True,check=True).stdout
    n=len(raw)//(W*H*3); assert n*W*H*3==len(raw)
    means=bytearray()
    for f in range(n):
        base=f*W*H*3
        for by in range(0,H,16):
            for bx in range(0,W,16):
                for c in range(3):
                    s=0
                    for y in range(by,by+16):
                        a=base+(y*W+bx)*3+c; s+=sum(raw[a:a+48:3])
                    means.append((s+128)//256)
    stem=os.path.splitext(name)[0]
    open(f'{D}/{stem}.medias','wb').write(means)
    k=7*W*H*3; open(f'{D}/{stem}.rgb','wb').write(raw[k:k+W*H*3]); print(name,n)
FIN
