"""Grid Send 解码器（目标电脑用）

依赖：pip install opencv-python numpy
用法：
  python decode.py 视频.mp4                 # 录像
  python decode.py 照片1.jpg 照片2.jpg ...   # 一张或多张照片（多帧时每帧拍一张）
  python decode.py 输入... -o out.txt         # 指定输出文件（默认 recovered.txt）
"""
import argparse, itertools, os, struct, sys, zlib
import cv2
import numpy as np

W, H, S = 36, 22, 20          # 网格 36x22，矫正后每格 20px
PKT, PAYLOAD_MAX = 136, 124
IMG_EXT = {'.jpg', '.jpeg', '.png', '.bmp', '.webp', '.tif', '.tiff', '.heic'}


def order_pts(pts):
    pts = pts.reshape(4, 2).astype(np.float32)
    s, d = pts.sum(1), np.diff(pts, axis=1).ravel()
    return np.array([pts[np.argmin(s)], pts[np.argmin(d)],
                     pts[np.argmax(s)], pts[np.argmax(d)]], np.float32)


def candidate_quads(frame):
    """找画面里所有像矩形的轮廓（白框外沿 / 白框内沿都可能被找到）。"""
    gray = cv2.cvtColor(frame, cv2.COLOR_BGR2GRAY)
    blur = cv2.GaussianBlur(gray, (5, 5), 0)
    min_area = frame.shape[0] * frame.shape[1] * 0.03
    quads = []
    bins = [cv2.threshold(blur, 0, 255, cv2.THRESH_BINARY + cv2.THRESH_OTSU)[1]]
    bins.append(cv2.adaptiveThreshold(blur, 255, cv2.ADAPTIVE_THRESH_MEAN_C,
                                      cv2.THRESH_BINARY, 51, -5))
    for th in bins:
        cnts, _ = cv2.findContours(th, cv2.RETR_LIST, cv2.CHAIN_APPROX_SIMPLE)
        for c in sorted(cnts, key=cv2.contourArea, reverse=True)[:12]:
            if cv2.contourArea(c) < min_area:
                break
            for eps in (0.02, 0.01, 0.04):
                ap = cv2.approxPolyDP(c, eps * cv2.arcLength(c, True), True)
                if len(ap) == 4 and cv2.isContourConvex(ap):
                    quads.append(order_pts(ap))
                    break
    return quads


def read_grid(frame, src, inset):
    """inset=0: 四角是白框外沿；inset=1: 四角是白框内沿（黑圈外沿）。"""
    dst = np.array([[inset, inset], [W - inset, inset],
                    [W - inset, H - inset], [inset, H - inset]], np.float32) * S
    M = cv2.getPerspectiveTransform(src, dst)
    warped = cv2.warpPerspective(frame, M, (W * S, H * S))
    lab = cv2.cvtColor(warped, cv2.COLOR_BGR2LAB).astype(np.float32)
    grid = lab.reshape(H, S, W, S, 3)[:, 6:14, :, 6:14, :].mean(axis=(1, 3))
    calib = grid[2, 2:W - 2]
    refs = np.array([np.median(calib[k::4], axis=0) for k in range(4)])
    cells = grid[3:H - 2, 2:W - 2].reshape(-1, 3)
    syms = np.argmin(np.linalg.norm(cells[:, None] - refs[None], axis=2), axis=1)
    syms = syms[:PKT * 4]
    raw = ((syms[0::4] << 6) | (syms[1::4] << 4) | (syms[2::4] << 2) | syms[3::4]).astype(np.uint8).tobytes()
    return raw


def parse(raw):
    if raw[:2] != b'\xa5\x5a':
        return None
    idx, total, plen = struct.unpack('>HHH', raw[2:8])
    crc = struct.unpack('>I', raw[132:136])[0]
    if plen <= PAYLOAD_MAX and idx < total and zlib.crc32(raw[:132]) & 0xFFFFFFFF == crc:
        return idx, total, raw[8:8 + plen]
    return None


def try_decode(frame):
    for src in candidate_quads(frame):
        for inset in (0, 1):
            res = parse(read_grid(frame, src, inset))
            if res:
                return res
            # 角点轻微抖动重试（照片透视/摩尔纹导致角点偏一点时）
            step = np.linalg.norm(src[1] - src[0]) / W * 0.25
            for dx, dy in itertools.product((-1, 1), repeat=2):
                res = parse(read_grid(frame, src + np.float32([dx, dy]) * step * np.float32([[-1, -1], [1, -1], [1, 1], [-1, 1]]), inset))
                if res:
                    return res
    # 最后再试缩小分辨率（大照片的轮廓有时更干净）
    h, w = frame.shape[:2]
    if max(h, w) > 1600:
        sc = 1280 / max(h, w)
        return try_decode(cv2.resize(frame, None, fx=sc, fy=sc, interpolation=cv2.INTER_AREA))
    return None


def frames_from(paths):
    for p in paths:
        if os.path.splitext(p)[1].lower() in IMG_EXT:
            img = cv2.imread(p)
            if img is None:
                print(f'无法读取图片: {p}')
                continue
            yield p, img
        else:
            cap = cv2.VideoCapture(p)
            n = 0
            while True:
                ok, f = cap.read()
                if not ok:
                    break
                n += 1
                yield f'{p}#{n}', f
            cap.release()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('inputs', nargs='+')
    ap.add_argument('-o', '--out', default='recovered.txt')
    a = ap.parse_args()

    chunks, total = {}, None
    for name, frame in frames_from(a.inputs):
        res = try_decode(frame)
        if not res:
            continue
        idx, total, data = res
        if idx not in chunks:
            chunks[idx] = data
            print(f'已捕获 {len(chunks)} / {total} 帧  (来源 {name}, 帧号 {idx + 1})')
            if len(chunks) == total:
                break

    if total is None:
        sys.exit('未识别到有效帧：请确认白色外框完整在画面内、画面不要太斜。')
    missing = [i + 1 for i in range(total) if i not in chunks]
    if missing:
        # 把缺帧之前的连续部分先解出来，方便确认已到手的内容
        prefix = b''.join(chunks[i] for i in range(missing[0] - 1))
        part = zlib.decompressobj().decompress(prefix).decode('utf-8', 'replace')
        part_path = a.out + '.partial'
        with open(part_path, 'w', encoding='utf-8', newline='') as f:
            f.write(part)
        print(f'第 1~{missing[0] - 1} 帧的内容已先解出 {len(part)} 字符 -> {part_path}')
        sys.exit(f'还缺 {len(missing)} 帧: {missing}（再录一段，录够 1.5 轮循环；可把多段视频一起传给本脚本）')

    text = zlib.decompress(b''.join(chunks[i] for i in range(total))).decode('utf-8')
    with open(a.out, 'w', encoding='utf-8', newline='') as f:
        f.write(text)
    print(f'还原完成，共 {len(text)} 字符 -> {a.out}')
    print('-' * 40)
    print(text if len(text) < 2000 else text[:2000] + '\n...')


if __name__ == '__main__':
    main()
