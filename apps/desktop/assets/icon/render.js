// The logo: an open book seen from its end, its pages fanning out into a papyrus plant.
// Modelled and lit in Blender through Baku. From this folder:
//   ba --session logo script render.js --root "$PWD" --params '{"kind":"full","out":"/tmp/full.png"}'
// "full" (13 pages) becomes Papyrus.icon/Assets/pages.png; "small" (7 thick pages) becomes
// small.png, for sizes where 13 would blur. Trim each, fit it to 790 px, centre it on 1024.
import bpy from 'bpy';
import { Vector } from 'mathutils';

const D = bpy.data, S = bpy.context.scene;
const small = params.kind === 'small';
const shape = small
  ? { pages: 7, width: .4, height: .8, bevel: .06, stems: 1, stemWidth: .62, gap: 0 }
  : { pages: 13, width: .15, height: .95, bevel: .03, stems: 3, stemWidth: .2, gap: .42 };

const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16));
const mix = (a, b, t) => '#' + rgb(a).map((v, i) => Math.round(v * (1 - t) + rgb(b)[i] * t).toString(16).padStart(2, '0')).join('');
const linear = h => rgb(h).map(v => v / 255).map(c => c <= .04045 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4).concat(1);
// Gold in the middle, through green, to teal at the edges (0 to 1).
const hue = a => a < .5 ? mix('#ffcf24', '#68cf66', a * 2) : mix('#68cf66', '#0f9c8e', a * 2 - 1);

// Paper: matt, a little rough, and it lets some light through.
function paper(name, hex) {
  const m = D.materials.new(name); m.use_nodes = true;
  const n = m.node_tree.nodes, l = m.node_tree.links;
  const p = n.get('Principled BSDF'), out = n.get('Material Output');
  p.inputs.get('Base Color').default_value = linear(hex);
  p.inputs.get('Roughness').default_value = .78;
  const at = n.new('ShaderNodeTexCoord'), noise = n.new('ShaderNodeTexNoise'), bump = n.new('ShaderNodeBump');
  noise.inputs.get('Scale').default_value = 26; noise.inputs.get('Detail').default_value = 8;
  bump.inputs.get('Strength').default_value = small ? 0 : .096; bump.inputs.get('Distance').default_value = .03;
  l.new(at.outputs.get('Object'), noise.inputs.get('Vector'));
  l.new(noise.outputs[0], bump.inputs.get('Height'));
  l.new(bump.outputs.get('Normal'), p.inputs.get('Normal'));
  const through = n.new('ShaderNodeBsdfTranslucent'), both = n.new('ShaderNodeMixShader');
  through.inputs.get('Color').default_value = linear(hex); both.inputs[0].default_value = .2;
  l.new(p.outputs[0], both.inputs[1]); l.new(through.outputs[0], both.inputs[2]);
  l.new(both.outputs[0], out.inputs.get('Surface'));
  return m;
}

// A strip of paper standing on its edge along a line of points.
function strip(name, pts, width, height, material) {
  const a = [], b = [];
  pts.forEach((p, i) => {
    const u = pts[Math.max(0, i - 1)], v = pts[Math.min(pts.length - 1, i + 1)];
    const dx = v[0] - u[0], dy = v[1] - u[1], k = Math.hypot(dx, dy) || 1, s = width / 2 / k;
    a.push([p[0] - dy * s, p[1] + dx * s]); b.push([p[0] + dy * s, p[1] - dx * s]);
  });
  const edge = a.concat(b.reverse()), c = D.curves.new(name, 'CURVE');
  c.dimensions = '2D'; c.fill_mode = 'BOTH';
  c.extrude = Math.max(height / 2 - shape.bevel, .001);
  c.bevel_depth = shape.bevel; c.bevel_resolution = 3; c.offset = -shape.bevel;
  const s = c.splines.new('POLY'); s.points.add(edge.length - 1);
  edge.forEach((q, i) => { s.points[i].co = [q[0], q[1], 0, 1]; });
  s.use_cyclic_u = true;
  const o = D.objects.new(name, c); o.location = [0, 0, height / 2];
  c.materials.append(material); S.collection.objects.link(o);
}
const bezier = (a, b, c, d, n = 60) => Array.from({ length: n + 1 }, (_, i) => {
  const t = i / n, s = 1 - t;
  return [0, 1].map(k => s * s * s * a[k] + 3 * s * s * t * b[k] + 3 * s * t * t * c[k] + t * t * t * d[k]);
});
const aim = (o, at) => { o.rotation_euler = new Vector(at).sub(o.location).to_track_quat('-Z', 'Y').to_euler(); };

for (const o of [...S.objects]) D.objects.remove(o, { do_unlink: true });
const world = S.world ?? D.worlds.new('world'); S.world = world; world.use_nodes = true;
const sky = [...world.node_tree.nodes].find(n => n.type === 'BACKGROUND');
sky.inputs[0].default_value = linear('#e6ecff'); sky.inputs[1].default_value = .72;
const light = D.lights.new('key', 'AREA');
light.shape = 'DISK'; light.size = 4; light.energy = 1650; light.color = linear('#fff1dd').slice(0, 3);
const key = D.objects.new('key', light); key.location = [-5, 6, 11]; aim(key, [0, 0, 0]); S.collection.objects.link(key);
const lens = D.cameras.new('camera'), camera = D.objects.new('camera', lens);
camera.location = [0, -5, 24]; lens.lens = 3.6 * Math.hypot(5, 24); aim(camera, [0, 0, .4]);
S.collection.objects.link(camera); S.camera = camera;

const Y = -.75;
for (let i = 0; i < shape.pages; i++) {
  const u = i / (shape.pages - 1) * 2 - 1, a = u * 94 * Math.PI / 180, far = Math.abs(u), r = 4.15 - .3 * far;
  strip('page' + i, bezier([u * .62, Y - .55], [u * .72, Y + .45],
    [Math.sin(a * .8) * r * .5, Y + Math.cos(a * .8) * r * .5], [Math.sin(a) * r, Y + Math.cos(a) * r]),
    shape.width, shape.height + .03 * (1 - far), paper('page' + i, hue(far)));
}
const stem = paper('stem', '#0f9c8e');
for (let i = 0; i < shape.stems; i++) {
  const x = (i - (shape.stems - 1) / 2) * shape.gap;
  strip('stem' + i, Array.from({ length: 40 }, (_, j) => [x * (1 - .35 * Math.sin(j / 39 * Math.PI)), Y - .42 - j / 39 * 3.03]),
    shape.stemWidth, shape.height - .12, stem);
}

S.render.engine = 'CYCLES'; S.cycles.device = 'GPU'; S.cycles.samples = 160; S.cycles.use_denoising = true;
S.render.film_transparent = true; S.view_settings.view_transform = 'Standard';
S.render.resolution_x = S.render.resolution_y = params.size ?? 2048; S.render.resolution_percentage = 100;
return (await ba.render.frame({ path: params.out, attach: 'none' })).path;
