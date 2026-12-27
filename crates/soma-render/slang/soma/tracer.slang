import soma.offset;
import soma.scene;

public struct Ray
{
    public float3 origin;
    public float3 direction;
    public float nearest;
    public float farthest;
}

bool hasDirection(Ray ray)
{
    return all(isfinite(ray.direction)) && any(ray.direction != 0.0);
}

RayDesc describe(Ray ray)
{
    RayDesc description;
    description.Origin = ray.origin;
    description.TMin = ray.nearest;
    description.Direction = ray.direction;
    description.TMax = ray.farthest;
    return description;
}

Hit firstHit<let flags : uint>(SceneData scene, Ray ray)
{
    Hit hit = {};
    if (!hasDirection(ray))
        return hit;

    RayQuery<flags> query;
    query.TraceRayInline(scene.surfaces, RAY_FLAG_NONE, 0xFF, describe(ray));
    while (query.Proceed())
    {
    }

    if (query.CommittedStatus() == COMMITTED_TRIANGLE_HIT)
    {
        hit.isFound = true;
        hit.distance = query.CommittedRayT();
        hit.barycentrics = query.CommittedTriangleBarycentrics();
        hit.instance = query.CommittedInstanceID();
        hit.triangle = query.CommittedPrimitiveIndex();
        hit.worldToObject = query.CommittedWorldToObject3x4();
    }
    return hit;
}

public Hit closestHit(SceneData scene, Ray ray)
{
    return firstHit<RAY_FLAG_NONE>(scene, ray);
}

static const uint LARGEST_FALSE_HIT_COUNT = 8;
static const float SMALLEST_DISTANCE = 1.17549435e-38;

public bool isOccludedAfterLeaving(SceneData scene, Ray ray)
{
    Hit hit = firstHit<RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH>(scene, ray);
    if (!hit.isFound || movesTowards(scene, hit, ray.origin, ray.direction))
        return hit.isFound;

    for (uint count = 0; count < LARGEST_FALSE_HIT_COUNT; count++)
    {
        hit = closestHit(scene, ray);
        if (!hit.isFound || movesTowards(scene, hit, ray.origin, ray.direction))
            return hit.isFound;
        ray.nearest = max(asfloat(asuint(hit.distance) + 1), SMALLEST_DISTANCE);
    }
    return false;
}
