#!/usr/bin/env bash
# 윈도우용 가벼운 FFmpeg를 리눅스에서 교차 빌드합니다.
# 기본 프리셋에 필요한 것만 넣습니다: 기본 코덱 전부 + x264, x265, VMAF, 엔비디아 NVENC, zlib(PNG)
# 사용: scripts/build-ffmpeg.sh <작업 폴더> <결과 폴더>
set -euo pipefail
WORK=$(realpath -m "$1"); OUT=$(realpath -m "$2")
FFMPEG=8.0.1 X265=4.1 VMAF=v3.0.0 NVH=12.2.72.0 ZLIB=1.3.1
HOST=x86_64-w64-mingw32
export CC=$HOST-gcc-posix CXX=$HOST-g++-posix AR=$HOST-ar RANLIB=$HOST-ranlib STRIP=$HOST-strip
P=$WORK/prefix; mkdir -p "$WORK/src" "$P"; cd "$WORK/src"
export PKG_CONFIG_PATH=$P/lib/pkgconfig PKG_CONFIG_LIBDIR=$P/lib/pkgconfig
J=$(nproc)
get() { [ -d "$2" ] || { mkdir -p "$2"; curl -fsSL "$1" | tar -x${3:-z} -C "$2" --strip-components=1; }; }

get https://github.com/madler/zlib/releases/download/v$ZLIB/zlib-$ZLIB.tar.gz zlib
[ -f $P/lib/libz.a ] || (cd zlib && make -s -f win32/Makefile.gcc PREFIX=$HOST- libz.a && install -D -m644 libz.a $P/lib/libz.a && install -m644 zlib.h zconf.h -D -t $P/include \
  && mkdir -p $P/lib/pkgconfig && printf 'prefix=%s\nlibdir=${prefix}/lib\nincludedir=${prefix}/include\nName: zlib\nDescription: zlib\nVersion: %s\nLibs: -L${libdir} -lz\nCflags: -I${includedir}\n' $P $ZLIB > $P/lib/pkgconfig/zlib.pc)

get https://github.com/FFmpeg/nv-codec-headers/releases/download/n$NVH/nv-codec-headers-$NVH.tar.gz nvh
make -s -C nvh PREFIX=$P install >/dev/null

get https://code.videolan.org/videolan/x264/-/archive/stable/x264-stable.tar.bz2 x264 j
[ -f $P/lib/libx264.a ] || (cd x264 && ./configure --host=$HOST --cross-prefix=$HOST- --prefix=$P --enable-static --disable-cli --enable-strip >/dev/null && make -s -j$J && make -s install)

[ -d x265 ] || git clone -q --depth 1 -b $X265 https://bitbucket.org/multicoreware/x265_git x265
[ -f $P/lib/libx265.a ] || (mkdir -p x265/b && cd x265/b && cmake ../source -G Ninja -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_C_COMPILER=$CC -DCMAKE_CXX_COMPILER=$CXX -DCMAKE_RC_COMPILER=$HOST-windres \
  -DCMAKE_INSTALL_PREFIX=$P -DCMAKE_BUILD_TYPE=Release -DENABLE_SHARED=OFF -DENABLE_CLI=OFF -DENABLE_PIC=ON >/dev/null && ninja >/dev/null && ninja install >/dev/null \
  && sed -i 's/^Libs.private:.*/Libs.private: -lstdc++ -lwinpthread/' $P/lib/pkgconfig/x265.pc)

[ -d vmaf ] || git clone -q --depth 1 -b $VMAF https://github.com/Netflix/vmaf vmaf
if [ ! -f $P/lib/libvmaf.a ]; then
  printf "[binaries]\nc='%s'\ncpp='%s'\nar='%s'\nstrip='%s'\nwindres='%s'\n[host_machine]\nsystem='windows'\ncpu_family='x86_64'\ncpu='x86_64'\nendian='little'\n" $CC $CXX $AR $STRIP $HOST-windres > cross.txt
  meson setup vmaf/b vmaf/libvmaf --cross-file cross.txt --prefix=$P --libdir=lib --buildtype=release --default-library=static -Dbuilt_in_models=true -Denable_tests=false -Denable_docs=false -Denable_float=false >/dev/null
  ninja -C vmaf/b install >/dev/null
fi
# libvmaf에는 C++ 코드가 있어 정적 연결 때 C++ 런타임이 필요
V=$P/lib/pkgconfig/libvmaf.pc
if ! grep -q -- '-lstdc++' $V; then if grep -q '^Libs.private:' $V; then sed -i 's/^Libs.private:.*/& -lstdc++/' $V; else echo 'Libs.private: -lstdc++' >> $V; fi; fi

get https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz ffmpeg J
cd ffmpeg
./configure --prefix=$WORK/ffout --target-os=mingw32 --arch=x86_64 --cross-prefix=$HOST- --cc=$CC --cxx=$CXX --pkg-config=pkg-config --pkg-config-flags=--static \
  --enable-gpl --enable-shared --disable-static --disable-autodetect --disable-doc --disable-ffplay --disable-indevs --enable-indev=lavfi --disable-outdevs --disable-network --disable-debug \
  --enable-w32threads --enable-zlib --enable-libx264 --enable-libx265 --enable-libvmaf --enable-ffnvcodec --enable-nvenc \
  --extra-cflags="-I$P/include" --extra-ldflags="-L$P/lib" >/dev/null
make -s -j$J >/dev/null && make -s install >/dev/null
rm -rf "$OUT"; mkdir -p "$OUT"
cp $WORK/ffout/bin/{ffmpeg,ffprobe}.exe $WORK/ffout/bin/*.dll "$OUT"/
# x265(C++)와 스레드가 쓰는 런타임
for d in libstdc++-6.dll libgcc_s_seh-1.dll libwinpthread-1.dll; do f=$($CXX -print-file-name=$d); [ -f "$f" ] || f=/usr/$HOST/lib/$d; cp "$f" "$OUT"/; done
$STRIP "$OUT"/*.exe "$OUT"/*.dll
cp COPYING.GPLv3 "$OUT/LICENSE.txt"
printf 'FFmpeg %s (GPL v3), SID Encoder용 빌드\r\nx264, x265 %s, libvmaf %s, nv-codec-headers %s, zlib %s\r\nSource: https://ffmpeg.org/releases/ffmpeg-%s.tar.xz\r\nBuild script: scripts/build-ffmpeg.sh (https://github.com/min2786/encoder)\r\n' $FFMPEG $X265 $VMAF $NVH $ZLIB $FFMPEG > "$OUT/README.txt"
echo "결과:"; du -ch "$OUT"/* | tail -1
