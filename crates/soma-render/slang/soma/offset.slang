import soma.scene;

static const float ROUNDING = 1.0 / 16777216.0;
static const float OFFSETS_FROM_AN_EDGE = 4.0;

struct ObjectTransform
{
    float3x3 linear;
    float3 translation;

    float3 apply(float3 position)
    {
        return mul(linear, position) + translation;
    }
}

ObjectTransform objectTransform(Hit hit)
{
    float3x4 rows = hit.worldToObject;
    ObjectTransform transform;
    transform.linear = float3x3(rows[0].xyz, rows[1].xyz, rows[2].xyz);
    transform.translation = float3(rows[0].w, rows[1].w, rows[2].w);
    return transform;
}

float3 magnitudeOfRows(StructuredBuffer<float4> rows, uint index, float3 vector)
{
    return float3(
        dot(abs(rows[3 * index].xyz), vector),
        dot(abs(rows[3 * index + 1].xyz), vector),
        dot(abs(rows[3 * index + 2].xyz), vector));
}

public float safeOffset(SceneData scene, Hit hit, SurfacePoint point)
{
    ObjectTriangle triangle = objectTriangle(scene, hit);
    float3 normal = triangle.normal();
    float3 weight = abs(normal);
    float3 objectPosition = triangle.at(hit.barycentrics);
    float3 extent =
        max(max(abs(triangle.edge1), abs(triangle.edge2)), abs(triangle.edge1 - triangle.edge2));

    ObjectTransform transform = objectTransform(hit);
    float3 slope = mul(normal, transform.linear);
    float3 slopeWeight = mul(weight, abs(transform.linear));
    float height = dot(slope, point.geometricNormal);

    float transformError = abs(dot(normal, transform.apply(point.position) - objectPosition))
        + ROUNDING * (13.0 * (dot(slopeWeight, abs(point.position)) + dot(weight, abs(transform.translation)))
            + 4.0 * dot(weight, abs(objectPosition)));

    float3 reach = magnitudeOfRows(scene.instanceTransforms, hit.instance, extent);
    float directionError =
        dot(abs(slope - height * point.geometricNormal) + 8.0 * ROUNDING * slopeWeight, reach);

    float triangleError = abs(dot(normal, triangle.edge1)) + abs(dot(normal, triangle.edge2))
        + ROUNDING * (20.0 * dot(weight, float3(largestComponent(extent)))
            + 2.0 * dot(weight, abs(triangle.first)));

    float smallestHeight =
        height - 8.0 * ROUNDING * dot(slopeWeight, abs(point.geometricNormal));
    float offset = (transformError + directionError + triangleError) / smallestHeight;
    return smallestHeight > 0.0 && isfinite(offset) ? (1.0 + 32.0 * ROUNDING) * offset : 0.0;
}

public Hit awayFromEdges(SceneData scene, Hit hit, SurfacePoint point)
{
    TriangleCorners triangle = triangleCorners(scene, hit);
    float3 lengths =
        float3(length(triangle.edges[1]), length(triangle.edges[2]), length(triangle.edges[0]));
    float area = length(cross(triangle.edges[0], triangle.edges[1]));
    if (!(area > 0.0))
        return hit;
    float distance = OFFSETS_FROM_AN_EDGE * safeOffset(scene, hit, point);
    float3 least = min(distance * lengths / area, float3(1.0 / 3.0));
    float3 weights = float3(1.0 - hit.barycentrics.x - hit.barycentrics.y, hit.barycentrics);
    if (all(weights >= least))
        return hit;
    weights = max(weights, least);
    hit.barycentrics = weights.yz / (weights.x + weights.y + weights.z);
    return hit;
}

public float3 leaveSurface(SceneData scene, Hit hit, SurfacePoint point, bool isTowardsFront)
{
    float offset = safeOffset(scene, hit, point);
    return point.position + (isTowardsFront ? offset : -offset) * point.geometricNormal;
}

public bool movesTowards(SceneData scene, Hit hit, float3 origin, float3 direction)
{
    ObjectTriangle triangle = objectTriangle(scene, hit);
    float3 normal = triangle.normal();
    if (all(normal == 0.0))
        return false;
    float3 weight = abs(normal);
    ObjectTransform transform = objectTransform(hit);
    float3 slopeWeight = mul(weight, abs(transform.linear));

    float height = dot(normal, transform.apply(origin) - triangle.first);
    float heightError = abs(dot(normal, triangle.edge1)) + abs(dot(normal, triangle.edge2))
        + ROUNDING * (8.0 * (dot(slopeWeight, abs(origin)) + dot(weight, abs(transform.translation)))
            + 4.0 * dot(weight, abs(triangle.first) + abs(triangle.edge1) + abs(triangle.edge2)));
    float speed = dot(mul(normal, transform.linear), direction);
    float speedError = 8.0 * ROUNDING * dot(slopeWeight, abs(direction));
    return height > heightError ? speed < -speedError : height < -heightError && speed > speedError;
}
