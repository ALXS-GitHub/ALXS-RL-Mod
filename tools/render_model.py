"""Render a preview model (GLB from `models_get` / `model_export`) with an image
on its `body` material, to check geometry and the decal UV channel by eye.

Run with Blender (headless):
  blender --background --python tools/render_model.py -- <model.glb> <image|COLOR_GRID|NONE> <out prefix> [views]

  image  : a PNG in skin UV space (hybrid_art.png, a template…) applied with
           TEXCOORD_0, or COLOR_GRID (Blender's lettered checker), or NONE.
  views  : comma list of fl, fr, rl, rr (front/rear-left/right 3/4), top,
           bottom, side (car's right), left, front, rear. Default fl,top,side,rr.
Writes <out prefix>_<view>.png (Workbench, studio light). Use absolute paths.
Readable text on both sides of the car = not mirrored, decal channel right.
"""
import sys

import bpy
import mathutils

argv = sys.argv[sys.argv.index('--') + 1:]
glb, image, out = argv[0], argv[1], argv[2]
views = (argv[3] if len(argv) > 3 else 'fl,top,side,rr').split(',')

bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=glb)
scene = bpy.context.scene

img = None
if image == 'COLOR_GRID':
    img = bpy.data.images.new('grid', 2048, 2048)
    img.generated_type = 'COLOR_GRID'
elif image != 'NONE':
    img = bpy.data.images.load(image)
    img.alpha_mode = 'NONE'  # the hybrid art's alpha is a highlight mask

for mat in (m for m in bpy.data.materials if m.name.split('.')[0] == 'body'):
    if img is None:
        break
    mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next(n for n in nt.nodes if n.type == 'BSDF_PRINCIPLED')
    for link in list(bsdf.inputs['Base Color'].links):
        nt.links.remove(link)
    tex = nt.nodes.new('ShaderNodeTexImage')
    tex.image = img
    uv = nt.nodes.new('ShaderNodeUVMap')
    owner = next((o for o in bpy.data.objects
                  if o.type == 'MESH' and any(s.material == mat for s in o.material_slots)), None)
    if owner is not None:
        uv.uv_map = owner.data.uv_layers[0].name  # TEXCOORD_0
    nt.links.new(uv.outputs['UV'], tex.inputs['Vector'])
    nt.links.new(tex.outputs['Color'], bsdf.inputs['Base Color'])
    nt.nodes.active = tex  # Workbench shows the active image node

lo = mathutils.Vector((1e9,) * 3)
hi = mathutils.Vector((-1e9,) * 3)
for o in (o for o in bpy.data.objects if o.type == 'MESH'):
    for corner in o.bound_box:
        w = o.matrix_world @ mathutils.Vector(corner)
        lo = mathutils.Vector(map(min, lo, w))
        hi = mathutils.Vector(map(max, hi, w))
centre = (lo + hi) / 2
print('BOUNDS (Blender axes, m)', tuple(round(v, 3) for v in lo), tuple(round(v, 3) for v in hi))

scene.render.engine = 'BLENDER_WORKBENCH'
scene.display.shading.light = 'STUDIO'
scene.display.shading.color_type = 'TEXTURE'
scene.display.shading.show_backface_culling = True  # inverted faces would show holes
scene.render.resolution_x = 900
scene.render.resolution_y = 700
scene.world = bpy.data.worlds.new('world')

cam = bpy.data.objects.new('cam', bpy.data.cameras.new('cam'))
scene.collection.objects.link(cam)
scene.camera = cam

# The glTF importer maps glTF (Y up, +Z front) to Blender (Z up): car front = -Y,
# car left = +X.
directions = {
    'fl': (0.8, -1.0, 0.55), 'fr': (-0.8, -1.0, 0.55), 'rl': (0.8, 1.0, 0.55), 'rr': (-0.8, 1.0, 0.55),
    'top': (0.0, -0.001, 1.0), 'bottom': (0.0, 0.001, -1.0), 'side': (-1.0, 0.0, 0.15),
    'left': (1.0, 0.0, 0.15), 'front': (0.0, -1.0, 0.2), 'rear': (0.0, 1.0, 0.25),
}
distance = max(hi - lo) * 1.6
for view in views:
    cam.location = centre + mathutils.Vector(directions[view]).normalized() * distance
    cam.rotation_euler = (centre - cam.location).to_track_quat('-Z', 'Y').to_euler()
    scene.render.filepath = f'{out}_{view}.png'
    bpy.ops.render.render(write_still=True)
