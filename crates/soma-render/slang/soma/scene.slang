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
}

public struct Hit
{
    public bool isFound;
    public float distance;
    public float2 barycentrics;
    public uint instance;
    public uint triangle;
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

float largestComponent(float3 vector)
{
    return max(abs(vector.x), max(abs(vector.y), abs(vector.z)));
}

float3 unitVector(float3 direction)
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

public SurfacePoint surfacePoint(SceneData scene, Hit hit, float3 direction)
{
    InstanceRecord record = loadInstance(scene, hit.instance);
    uint triangleIndex = record.firstTriangle + hit.triangle;
    uint4 triangle = scene.triangles[triangleIndex];
    uint3 corners = triangle.xyz;
    float3 weights = float3(1.0 - hit.barycentrics.x - hit.barycentrics.y, hit.barycentrics);

    float3 first = loadTriple(scene.points, record.firstPoint + corners.x);
    float3 edge1 = loadTriple(scene.points, record.firstPoint + corners.y) - first;
    float3 edge2 = loadTriple(scene.points, record.firstPoint + corners.z) - first;
    float3 objectPosition = first + weights.y * edge1 + weights.z * edge2;
    float3 objectNormal = unitVector(uncontractedCross(unitVector(edge1), unitVector(edge2)));
    float3 objectSmoothNormal =
        smoothObjectNormal(scene, record, hit.triangle, corners, weights, objectNormal);
    TexturePoint texture =
        texturePoint(scene, record, hit.triangle, corners, weights, edge1, edge2);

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
    point.material = scene.instanceMaterials[record.firstMaterial + scene.triangleSlots[triangleIndex]];
    point.object = record.object;
    point.instance = record.instance;
    return point;
}
