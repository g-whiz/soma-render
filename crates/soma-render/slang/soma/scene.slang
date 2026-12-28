import soma.color;
import soma.constants;

public struct SceneData
{
    public RaytracingAccelerationStructure surfaces;
    public StructuredBuffer<float> points;
    public StructuredBuffer<float> normals;
    public StructuredBuffer<float> uvs;
    public StructuredBuffer<uint4> triangles;
    public StructuredBuffer<uint> triangleSlots;
    public StructuredBuffer<uint4> instances;
    public StructuredBuffer<float4> normalTransforms;
    public StructuredBuffer<float4> instanceTransforms;
    public StructuredBuffer<uint> instanceMaterials;
    public StructuredBuffer<uint> materialIndices;
    public StructuredBuffer<float4> materials;
}

public struct Hit
{
    public bool isFound;
    public float distance;
    public float2 barycentrics;
    public uint instance;
    public uint triangle;
    public float3x4 worldToObject;
}

public struct SurfacePoint
{
    public float2 uv;
    public float2 barycentrics;
    public float distance;
    public float3 position;
    public float3 geometricNormal;
    public float3 smoothNormal;
    public float3 shadingNormal;
    public float3 tangent;
    public bool isFront;
    public uint sourceFace;
    public uint materialSlot;
    public uint material;
    public uint object;
    public uint instance;
}

enum VertexLayout : uint
{
    Absent = 0,
    PerPoint = 1,
    PerCorner = 2,
}

struct InstanceRecord
{
    uint firstPoint;
    uint firstTriangle;
    uint firstNormal;
    uint firstUv;
    uint firstMaterial;
    uint object;
    uint instance;
    VertexLayout normalLayout;
    VertexLayout uvLayout;
}

InstanceRecord loadInstance(SceneData scene, uint index)
{
    uint4 offsets = scene.instances[2 * index];
    uint4 identity = scene.instances[2 * index + 1];

    InstanceRecord record;
    record.firstPoint = offsets.x;
    record.firstTriangle = offsets.y;
    record.firstNormal = offsets.z;
    record.firstUv = offsets.w;
    record.firstMaterial = identity.x;
    record.object = identity.y;
    record.instance = identity.z;
    record.normalLayout = VertexLayout(identity.w & 3);
    record.uvLayout = VertexLayout((identity.w >> 2) & 3);
    return record;
}

float2 loadPair(StructuredBuffer<float> values, uint index)
{
    return float2(values[2 * index], values[2 * index + 1]);
}

float3 loadTriple(StructuredBuffer<float> values, uint index)
{
    return float3(values[3 * index], values[3 * index + 1], values[3 * index + 2]);
}

uint3 vertexIndices(VertexLayout layout, uint first, uint triangle, uint3 corners)
{
    return first + (layout == VertexLayout.PerCorner ? 3 * triangle + uint3(0, 1, 2) : corners);
}

public float largestComponent(float3 vector)
{
    return max(abs(vector.x), max(abs(vector.y), abs(vector.z)));
}

public float3 unitVector(float3 direction)
{
    float largest = largestComponent(direction);
    return largest > 0.0 ? normalize(direction / largest) : float3(0.0);
}

float3 uncontractedCross(float3 a, float3 b)
{
    precise float3 result = float3(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x);
    return result;
}

float3 applyRows(StructuredBuffer<float4> rows, uint index, float4 vector)
{
    return float3(
        dot(rows[3 * index], vector),
        dot(rows[3 * index + 1], vector),
        dot(rows[3 * index + 2], vector));
}

float3 directionOfIncreasingU(float3 edge1, float3 edge2, float2 uvEdge1, float2 uvEdge2)
{
    float largestEdge = max(largestComponent(edge1), largestComponent(edge2));
    float largestUvEdge = largestComponent(float3(max(abs(uvEdge1), abs(uvEdge2)), 0.0));
    if (!(largestEdge > 0.0 && largestUvEdge > 0.0))
        return float3(0.0);
    uvEdge1 /= largestUvEdge;
    uvEdge2 /= largestUvEdge;
    float determinant = uvEdge1.x * uvEdge2.y - uvEdge1.y * uvEdge2.x;
    return unitVector(
        sign(determinant) * (uvEdge2.y * (edge1 / largestEdge) - uvEdge1.y * (edge2 / largestEdge)));
}

float3 normalTowardsViewer(float3 smoothNormal, float3 geometricNormal, bool isFront, float3 direction)
{
    float3 facing = isFront ? geometricNormal : -geometricNormal;
    float3 turned = dot(smoothNormal, facing) < 0.0 ? -smoothNormal : smoothNormal;
    return dot(turned, direction) < 0.0 ? turned : facing;
}

float3 smoothObjectNormal(
    SceneData scene, InstanceRecord record, uint triangle, uint3 corners, float3 weights, float3 fallback)
{
    if (record.normalLayout == VertexLayout.Absent)
        return fallback;
    uint3 indices = vertexIndices(record.normalLayout, record.firstNormal, triangle, corners);
    float3 normal = weights.x * loadTriple(scene.normals, indices.x)
        + weights.y * loadTriple(scene.normals, indices.y)
        + weights.z * loadTriple(scene.normals, indices.z);
    return any(normal != 0.0) ? unitVector(normal) : fallback;
}

struct TexturePoint
{
    float2 uv;
    float3 objectTangent;
}

TexturePoint texturePoint(
    SceneData scene, InstanceRecord record, uint triangle, uint3 corners, float3 weights, float3 edge1, float3 edge2)
{
    TexturePoint point = {};
    if (record.uvLayout == VertexLayout.Absent)
        return point;
    uint3 indices = vertexIndices(record.uvLayout, record.firstUv, triangle, corners);
    float2 first = loadPair(scene.uvs, indices.x);
    float2 uvEdge1 = loadPair(scene.uvs, indices.y) - first;
    float2 uvEdge2 = loadPair(scene.uvs, indices.z) - first;
    point.uv = first + weights.y * uvEdge1 + weights.z * uvEdge2;
    point.objectTangent = directionOfIncreasingU(edge1, edge2, uvEdge1, uvEdge2);
    return point;
}

float3 normalInWorld(SceneData scene, uint instance, float3 objectNormal)
{
    return unitVector(applyRows(scene.normalTransforms, instance, float4(objectNormal, 0.0)));
}

public struct ObjectTriangle
{
    public float3 first;
    public float3 edge1;
    public float3 edge2;

    public float3 at(float2 barycentrics)
    {
        return first + barycentrics.x * edge1 + barycentrics.y * edge2;
    }

    public float3 normal()
    {
        return unitVector(uncontractedCross(unitVector(edge1), unitVector(edge2)));
    }
}

float3[3] trianglePoints(SceneData scene, InstanceRecord record, uint3 corners)
{
    return {
        loadTriple(scene.points, record.firstPoint + corners.x),
        loadTriple(scene.points, record.firstPoint + corners.y),
        loadTriple(scene.points, record.firstPoint + corners.z),
    };
}

ObjectTriangle loadTriangle(SceneData scene, InstanceRecord record, uint3 corners)
{
    float3 points[3] = trianglePoints(scene, record, corners);
    ObjectTriangle triangle;
    triangle.first = points[0];
    triangle.edge1 = points[1] - points[0];
    triangle.edge2 = points[2] - points[0];
    return triangle;
}

public ObjectTriangle objectTriangle(SceneData scene, Hit hit)
{
    InstanceRecord record = loadInstance(scene, hit.instance);
    return loadTriangle(scene, record, scene.triangles[record.firstTriangle + hit.triangle].xyz);
}

public SurfacePoint surfacePoint(SceneData scene, Hit hit, float3 direction)
{
    InstanceRecord record = loadInstance(scene, hit.instance);
    uint triangleIndex = record.firstTriangle + hit.triangle;
    uint4 triangle = scene.triangles[triangleIndex];
    uint3 corners = triangle.xyz;
    float3 weights = float3(1.0 - hit.barycentrics.x - hit.barycentrics.y, hit.barycentrics);

    ObjectTriangle shape = loadTriangle(scene, record, corners);
    float3 objectPosition = shape.at(hit.barycentrics);
    float3 objectNormal = shape.normal();
    float3 objectSmoothNormal =
        smoothObjectNormal(scene, record, hit.triangle, corners, weights, objectNormal);
    TexturePoint texture =
        texturePoint(scene, record, hit.triangle, corners, weights, shape.edge1, shape.edge2);

    SurfacePoint point;
    point.uv = texture.uv;
    point.barycentrics = hit.barycentrics;
    point.distance = hit.distance;
    point.position = applyRows(scene.instanceTransforms, hit.instance, float4(objectPosition, 1.0));
    point.geometricNormal = normalInWorld(scene, hit.instance, objectNormal);
    point.smoothNormal = normalInWorld(scene, hit.instance, objectSmoothNormal);
    point.isFront = dot(direction, point.geometricNormal) < 0.0;
    point.shadingNormal =
        normalTowardsViewer(point.smoothNormal, point.geometricNormal, point.isFront, direction);
    point.tangent = unitVector(
        applyRows(scene.instanceTransforms, hit.instance, float4(texture.objectTangent, 0.0)));
    point.sourceFace = triangle.w;
    point.materialSlot = record.firstMaterial + scene.triangleSlots[triangleIndex];
    point.material = scene.instanceMaterials[point.materialSlot];
    point.object = record.object;
    point.instance = record.instance;
    return point;
}

public struct TriangleCorners
{
    public float3 points[3];
    public float3 edges[3];
}

public TriangleCorners triangleCorners(SceneData scene, Hit hit)
{
    InstanceRecord record = loadInstance(scene, hit.instance);
    uint3 corners = scene.triangles[record.firstTriangle + hit.triangle].xyz;
    float3 points[3] = trianglePoints(scene, record, corners);

    TriangleCorners triangle;
    for (uint corner = 0; corner < 3; corner++)
    {
        float3 edge = points[(corner + 1) % 3] - points[corner];
        triangle.points[corner] =
            applyRows(scene.instanceTransforms, hit.instance, float4(points[corner], 1.0));
        triangle.edges[corner] =
            applyRows(scene.instanceTransforms, hit.instance, float4(edge, 0.0));
    }
    return triangle;
}

static const uint MATERIAL_ELEMENTS = 13;

public struct Material
{
    public SpectrumRecord baseColor;
    public SpectrumRecord secondBaseColor;
    public SpectrumRecord specularColor;
    public SpectrumRecord emissionColor;
    public SpectrumRecord transmissionColor;
    public float2 tiling;
    public float2 offset;
    public float baseWeight;
    public float metalness;
    public float specularWeight;
    public float emissionLuminance;
    public float roughness;
    public float ior;
    public float opacity;
    public float transmissionWeight;
    public float absorptionLength;
    public float dispersion;
    public bool hasTexture;

    public bool isGlass()
    {
        return transmissionWeight > 0.0 && metalness < 1.0;
    }
}

public struct Interior
{
    public SpectrumRecord color;
    public float absorptionLength;
    public float specularWeight;
    public float ior;
}

SpectrumRecord spectrumOf(float4 coefficients, float3 rgb, float illuminant)
{
    SpectrumRecord spectrum;
    spectrum.coefficients = coefficients;
    spectrum.rgb = float4(rgb, illuminant);
    return spectrum;
}

public Material loadMaterial(SceneData scene, uint materialSlot)
{
    uint first = MATERIAL_ELEMENTS * scene.materialIndices[materialSlot];
    float4 base = scene.materials[first];
    float4 second = scene.materials[first + 1];
    float4 specular = scene.materials[first + 2];
    float4 emission = scene.materials[first + 3];
    float4 surface = scene.materials[first + 4];
    float4 placement = scene.materials[first + 5];
    float4 transmission = scene.materials[first + 10];
    float4 interior = scene.materials[first + 12];

    Material material;
    material.baseColor = spectrumOf(scene.materials[first + 6], base.xyz, NO_ILLUMINANT);
    material.baseWeight = base.w;
    material.secondBaseColor = spectrumOf(scene.materials[first + 7], second.xyz, NO_ILLUMINANT);
    material.metalness = second.w;
    material.specularColor =
        spectrumOf(scene.materials[first + 8], specular.xyz, NO_ILLUMINANT);
    material.specularWeight = specular.w;
    material.emissionColor =
        spectrumOf(scene.materials[first + 9], emission.xyz, DAYLIGHT_ILLUMINANT);
    material.emissionLuminance = emission.w;
    material.roughness = surface.x;
    material.ior = surface.y;
    material.opacity = surface.z;
    material.hasTexture = surface.w != 0.0;
    material.tiling = placement.xy;
    material.offset = placement.zw;
    material.transmissionColor =
        spectrumOf(scene.materials[first + 11], transmission.xyz, NO_ILLUMINANT);
    material.transmissionWeight = transmission.w;
    material.absorptionLength = interior.x;
    material.dispersion = interior.y;
    return material;
}

public Interior loadInterior(SceneData scene, uint materialIndex)
{
    uint first = MATERIAL_ELEMENTS * materialIndex;
    Interior interior;
    interior.color = spectrumOf(
        scene.materials[first + 11], scene.materials[first + 10].xyz, NO_ILLUMINANT);
    interior.absorptionLength = scene.materials[first + 12].x;
    interior.specularWeight = scene.materials[first + 2].w;
    interior.ior = scene.materials[first + 4].y;
    return interior;
}
