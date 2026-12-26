from PIL import Image

def gamma_correction(value):
    return ((value + 0.055) / 1.055) ** 2.4 if value > 0.04045 else value / 12.92

def rgb_to_xyz(R, G, B):
    R = gamma_correction(R / 255.0)
    G = gamma_correction(G / 255.0)
    B = gamma_correction(B / 255.0)

    X = 0.4124564 * R + 0.3575761 * G + 0.1804375 * B
    Y = 0.2126729 * R + 0.7151522 * G + 0.0721750 * B
    Z = 0.0193339 * R + 0.1191920 * G + 0.9503041 * B

    return X, Y, Z

def xyz_to_lab(X, Y, Z):
    X /= 0.950456
    Y /= 1.0
    Z /= 1.088754

    def f(t):
        return t ** (1/3) if t > 0.008856 else 7.787 * t + 16 / 116

    L = 116 * f(Y) - 16
    a = 500 * (f(X) - f(Y))
    b = 200 * (f(Y) - f(Z))

    return L, a, b

def rgb_to_lab(R, G, B):
    X, Y, Z = rgb_to_xyz(R, G, B)
    L, a, b = xyz_to_lab(X, Y, Z)
    return L, a, b
import math
# - L*代表明度，取值0~100

# - a*代表从绿色到红色的分量 ，取值-128~127

# - b*代表从蓝色到黄色的分量，取值-128~127
def clrDistance(lab1:list[int],lab2:list[int]):
    """ΔE = √((ΔL)^2 + (ΔA)^2 + (ΔB)^2)"""
    ΔL=lab1[0]-lab2[0]
    ΔA=lab1[1]-lab2[1]
    ΔB=lab1[2]-lab2[2]
    return math.sqrt(ΔL*ΔL+ΔA*ΔA+ΔB*ΔB)
# def 

def colorMatch(c, target, tol=30):
    """颜色相等/相似判断。c 和 target 可以是 int 或 (r,g,b) 元组"""
    if isinstance(c, (tuple, list)):
        return all(abs(a - b) <= tol for a, b in zip(c, target))
    return abs(c - target) <= tol

def find_bbox(img:Image.Image, target, tol=0, connectivity=4):
    """
    img: Image.Image
    target: 目标颜色
    tol: 容差（0 表示严格相等）
    返回 (min_x, min_y, max_x, max_y)，找不到返回 None
    """
    W,H = img.size

    # 1. 从左上扫描，找第一个匹配的种子点
    seed = None
    for y in range(H):
        for x in range(W):
            if colorMatch(img.getpixel((x,y)), target, tol):
                seed = (x, y)
                break
        if seed:
            break
    if seed is None:
        return None

    # 2. 显式栈 DFS，同时维护 bbox
    visited = [[False] * W for _ in range(H)]
    stack = [seed]

    min_x = max_x = seed[0]
    min_y = max_y = seed[1]

    # 4 邻域：上下左右
    dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)]
    if connectivity == 8:
        dirs += [(1, 1), (1, -1), (-1, 1), (-1, -1)]

    while stack:
        x, y = stack.pop()

        # 越界
        if x < 0 or x >= W or y < 0 or y >= H:
            continue
        # 已访问
        if visited[y][x]:
            continue
        # 颜色不匹配
        if not colorMatch(img.getpixel((x,y)), target, tol):
            continue

        visited[y][x] = True

        # 更新 bbox
        if x < min_x: min_x = x
        if x > max_x: max_x = x
        if y < min_y: min_y = y
        if y > max_y: max_y = y

        # 把邻居压栈（不在这里判 visited，出栈时统一判，代码更简单）
        for dx, dy in dirs:
            stack.append((x + dx, y + dy))

    return (min_x, min_y, max_x, max_y)

def equivalentColor(image:Image.Image,selected:list[tuple],tol=20):
    image=image.convert("RGB")
    newImage=Image.new("L",(image.width,image.height),0)
    for y in range(image.height):
        for x in range(image.width):
            for color in selected:
                if colorMatch(color,image.getpixel((x,y)),tol):
                    newImage.putpixel((x,y),255 )
    return newImage
i=Image.open("test2.png")
i2=equivalentColor(i,[(5,5,5),(255,66,34)])
i2.save("eqed.png")
def erode(image:Image.Image,factor=3):
    image=image.convert("1")
    newImage=Image.new("1",(image.width,image.height),0)
    for y in range(factor,image.height-factor):
        for x in range(factor,image.width-factor):
            # print(image.getpixel((x,y)))
            if image.getpixel((x,y))==255:
                for y2 in range(y-factor,y+factor):
                    for x2 in range(x-factor,x+factor):
                        newImage.putpixel((x2,y2),255)
    return newImage
i3=erode(i2,8)
i3.save('i3.png')
bboxes=[]
bbox= find_bbox(i3,255,0,4)
while bbox is not None:
    print(bbox)
    bboxes.append(bbox)
    for y in range(bbox[1],bbox[3]+2):
        for x in range(bbox[0],bbox[2]+2):
            i3.putpixel((x,y),0)
    # i3.save("f.png")
    # break/
    bbox= find_bbox(i3,255,0,4)

def dhash(image, hash_size=16):
   # 缩放并灰度化
   resized = image.resize((hash_size + 1, hash_size)).convert('L')
   pixels = list(resized.getdata())
   # 计算差异值
   difference = []
   for row in range(hash_size):
       for col in range(hash_size):
           left_pixel = pixels[row * (hash_size + 1) + col]
           right_pixel = pixels[row * (hash_size + 1) + col + 1]
           difference.append(left_pixel > right_pixel)
   # 转换为哈希值
   decimal_value = 0
   hash_string = ""
   for index, value in enumerate(difference):
       if value:
           decimal_value += 2 ** (index % 8)
       if index % 8 == 7:
           hash_string += f"{decimal_value:02x}"
           decimal_value = 0
   return hash_string
# def hamming_distance(hash1, hash2):
#    # 计算汉明距离
    #留给rust实现吧
#    return sum(c1 != c2 for c1, c2 in zip(hash1, hash2))

for bbox in bboxes:
    cropped=i.crop(bbox)
    print(dhash(cropped))
    # break
def Crop(imagePath:str,x:int,y:int,w:int,h:int):
    ...
class r:
    def __init__(self,x:int,y:int,w:int,h:int,hash2:str) -> None:
        self.x=x;self.y=y;self.w=w;self.h=h
        self.hash=hash2
bboxes2:list[r]=[]
def GetAllWordStart(src:str, eqTolerance=20,erodeFactor=8,hashLength=16):
    bboxes2.clear()
    i=Image.open(src);
    i2=equivalentColor(i,[(5,5,5),(255,66,34)],eqTolerance)
    i3=erode(i2,erodeFactor)
    bboxes=[]
    bbox= find_bbox(i3,255,0,4)
    while bbox is not None:
        print(bbox)
        bboxes.append(bbox)
        for y in range(bbox[1],bbox[3]+2):
            for x in range(bbox[0],bbox[2]+2):
                i3.putpixel((x,y),0)
        # i3.save("f.png")
        # break/
        bbox= find_bbox(i3,255,0,4)
    for bbox in bboxes:
        cropped=i.crop(bbox)
        w=bbox[2]-bbox[0]
        h=bbox[3]-bbox[1]
        bboxes2.append(r(bbox[0],bbox[1],w,h,dhash(cropped)))
    return bboxes2.__len__
def GetAllWordNext(index):
    return bboxes2[index]
def GetAllWordEnd():
    bboxes2.clear()
    

        
        